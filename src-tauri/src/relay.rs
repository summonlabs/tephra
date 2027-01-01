//! Stands between Codex and Basalt and keeps cut-off text out of the history Codex sends back.
//!
//! In a long session a model may write a thought or remark of one word, or stop in mid-sentence. Codex resends all of
//! it, the model copies its own habit, and soon it writes nothing else. What happens to an item depends only on the item
//! and the one after it, so the start of the prompt stays the same from request to request and Basalt's cache still holds.
//!
//! After a compaction it says of the user's older messages that they were read. It also leaves out old pictures of the screen, many at a time, for the same reason, and adds the picture after an
//! action when the model's script did not pass it on.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// Thoughts and remarks shorter than this are stubs, unless they are a whole sentence.
const STUB: usize = 40;

/// The address to give Codex: the relay's, or Basalt's own where the relay cannot stand in between (https).
pub fn address() -> String {
    static PORT: OnceLock<Option<u16>> = OnceLock::new();
    let base = crate::basalt::base();
    if !base.starts_with("http://") {
        return base;
    }
    let port = PORT.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                thread::spawn(move || serve(client));
            }
        });
        Some(port)
    });
    port.map_or(base, |p| format!("http://127.0.0.1:{p}"))
}

fn serve(mut client: TcpStream) {
    if let Err(e) = pass(&client) {
        let body = format!("{{\"error\":{{\"message\":{}}}}}", Value::from(format!("Basalt is not answering: {e}")));
        let _ = write!(client, "HTTP/1.1 502 Bad Gateway\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    }
    // Whatever way that ended, the one that watches for Codex to hang up still holds the line open.
    let _ = client.shutdown(Shutdown::Both);
}

fn pass(client: &TcpStream) -> io::Result<()> {
    let mut from = BufReader::new(client.try_clone()?);
    let (mut head, mut length, mut chunked, mut packed) = (String::new(), 0usize, false, false);
    from.read_line(&mut head)?;
    if head.is_empty() {
        return Ok(());
    }
    let ours = head.starts_with("POST ") && head.split(' ').nth(1).is_some_and(|p| p.trim_end_matches('/').ends_with("/responses"));
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().map_err(io::Error::other)?,
            "transfer-encoding" => chunked = true,
            "connection" | "expect" => {}
            other => {
                packed |= other == "content-encoding";
                head += &line;
            }
        }
    }
    let mut body = vec![];
    if chunked {
        loop {
            let mut size = String::new();
            from.read_line(&mut size)?;
            let size = usize::from_str_radix(size.trim().split(';').next().unwrap_or(""), 16).map_err(io::Error::other)?;
            let start = body.len();
            body.resize(start + size, 0);
            from.read_exact(&mut body[start..])?;
            from.read_line(&mut String::new())?;
            if size == 0 {
                break;
            }
        }
    } else {
        body.resize(length, 0);
        from.read_exact(&mut body)?;
    }
    let mut request = if ours && !packed { serde_json::from_slice::<Value>(&body).ok() } else { None };
    // Codex gives only its compaction requests no tools.
    let compacting = request.as_ref().is_some_and(|r| r["tools"].as_array().is_none_or(|t| t.is_empty()));
    let marks = request.as_ref().map(crate::early::marks).unwrap_or_default();
    let session = request.as_ref().and_then(|r| r["prompt_cache_key"].as_str()).unwrap_or_default().to_string();
    let mut brought = request.as_ref().filter(|_| !compacting).map(|r| brings(r, &crate::computer::waiting(&session))).unwrap_or_default();
    // When Codex hangs up, as it does on Stop, Basalt must see that at once and stop working. Only a prompt it is still reading is
    // read to its end: Codex also hangs up for every word of the user, and the next request would have to read it all again.
    let line = Arc::new(Line { gone: AtomicBool::new(false), begun: AtomicBool::new(compacting || session.is_empty()), basalt: Mutex::new(None) });
    let watch = line.clone();
    thread::spawn(move || {
        let _ = io::copy(&mut from, &mut io::sink());
        watch.gone.store(true, Ordering::SeqCst);
        if watch.begun.load(Ordering::SeqCst) { watch.cut(); }
    });
    let mut reading = if session.is_empty() { None } else { Some(Reading::begin(&session, &line.gone)) };
    if line.gone.load(Ordering::SeqCst) { return Ok(()); }
    if compacting { reading = None; }
    if compacting {
        let done = request.as_ref().and_then(|r| crate::early::ready(&session, &marks, r["input"].as_array()?));
        if let Some(words) = done { return crate::early::answer(&mut &*client, &words, crate::early::size(&session)); }
    }
    if let Some(r) = request.as_mut() {
        rejoin(r, compacting, LONGEST);
        if tidy(r) | mark_read(r) | crate::jobs::keep_list(r) | crate::jobs::ask_list(r) | pass_on(r, compacting) | forget_pictures(r, ROOM.load(Ordering::Relaxed)) | same_start(r, compacting) {
            body = serde_json::to_vec(r)?;
        }
    }
    // Basalt then keeps a session in its own slot, and what is written beside it goes to another.
    let beside = ours && !session.is_empty() && several();
    let plain = head.clone();
    if beside { head += &format!("{SESSION}: {session}\r\n"); }
    let films = request.as_ref().is_some_and(|r| body.windows(13).any(|w| w == b"\"input_video\"") && r["input"].is_array());
    if films && NO_FILMS.load(Ordering::Relaxed) { if let Some(r) = request.as_mut() { without_films(r); body = serde_json::to_vec(r)?; } }
    let mut basalt = send(&head, &body)?;
    let _ = client.set_nodelay(true);
    // A Basalt without FFmpeg refuses every request with a clip, so from then on it gets none.
    if films && !NO_FILMS.load(Ordering::Relaxed) && !compacting {
        let mut start = [0; 12];
        basalt.read_exact(&mut start)?;
        let mut refusal = start.to_vec();
        if &start[9..] == b"400" { basalt.read_to_end(&mut refusal)?; }
        if refusal.len() > 12 && String::from_utf8_lossy(&refusal).to_lowercase().contains("video") {
            NO_FILMS.store(true, Ordering::Relaxed);
            if let Some(r) = request.as_mut() { without_films(r); body = serde_json::to_vec(r)?; }
            basalt = send(&head, &body)?;
        } else { (&*client).write_all(&refusal)?; }
    }
    // A compaction too big for the context must be cut to fit, or Codex drops a single old item and asks again,
    // hundreds of times.
    if let Some(request) = request.as_mut().filter(|_| compacting) {
        for _ in 0..4 {
            let mut start = [0; 12];
            basalt.read_exact(&mut start)?;
            if &start[9..] != b"400" {
                (&*client).write_all(&start)?;
                break;
            }
            let mut refusal = start.to_vec();
            basalt.read_to_end(&mut refusal)?;
            if !too_big(&String::from_utf8_lossy(&refusal)).is_some_and(|(have, room)| shorten(request, have, room)) {
                return (&*client).write_all(&refusal);
            }
            basalt = send(&head, &serde_json::to_vec(request)?)?;
        }
    }
    *line.basalt.lock().unwrap() = Some(basalt.try_clone()?);
    if line.gone.load(Ordering::SeqCst) && line.begun.load(Ordering::SeqCst) { return Ok(()); }
    let mut to = client;
    let room = ROOM.load(Ordering::Relaxed);
    let mut early = request.filter(|r| !compacting && beside && crate::early::wanted(&session, &marks, room, left(r, room)));
    let (mut buf, mut tail) = ([0u8; 16384], vec![]);
    const ANSWERS: &[u8] = b"response.output_item.added";
    loop {
        let n = match basalt.read(&mut buf) { Ok(0) | Err(_) => break, Ok(n) => n };
        let begins = !line.begun.load(Ordering::SeqCst) && {
            tail.extend_from_slice(&buf[..n]);
            tail.windows(ANSWERS.len()).any(|w| w == ANSWERS)
        };
        // The model has read them now. This has to be known before its answer arrives, which may be an action.
        if begins && !line.gone.load(Ordering::SeqCst) { crate::computer::were_read(&std::mem::take(&mut brought)); }
        if to.write_all(&buf[..n]).is_err() { line.gone.store(true, Ordering::SeqCst); }
        if line.begun.load(Ordering::SeqCst) {
            if line.gone.load(Ordering::SeqCst) { break; }
            continue;
        }
        if begins {
            line.begun.store(true, Ordering::SeqCst);
            reading = None;
            if line.gone.load(Ordering::SeqCst) { break; }
            // The summary begins once the prompt was read, so that it does not hold up this answer.
            if let Some(r) = early.take() {
                let head = format!("{plain}{SESSION}: {session}-summary\r\n");
                crate::early::begin(&session, marks.clone(), r, move |b| send(&head, b));
            }
        }
        tail.drain(..tail.len().saturating_sub(ANSWERS.len()));
    }
    drop(reading);
    line.cut();
    let _ = client.shutdown(Shutdown::Both);
    Ok(())
}

/// One request on its way: whether Codex hung up, and whether the answer has begun.
struct Line { gone: AtomicBool, begun: AtomicBool, basalt: Mutex<Option<TcpStream>> }
impl Line { fn cut(&self) { if let Some(b) = self.basalt.lock().unwrap().as_ref() { let _ = b.shutdown(Shutdown::Both); } } }

/// The sessions whose prompt Basalt is reading now. The next request of one waits for that, and then has little left to read.
/// Measured on 2026-12-29: six short remarks within 17 seconds let the same 59,000 tokens be begun anew each time, for 30 seconds.
static READS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static READ_ON: Condvar = Condvar::new();
struct Reading(String);
impl Reading {
    fn begin(session: &str, gone: &AtomicBool) -> Self {
        const LONGEST: Duration = Duration::from_secs(40);
        let began = Instant::now();
        let mut reads = READS.lock().unwrap();
        while reads.contains(session) && !gone.load(Ordering::SeqCst) && began.elapsed() < LONGEST { reads = READ_ON.wait_timeout(reads, Duration::from_millis(50)).unwrap().0; }
        // One that is no longer wanted leaves the place to the one it waited for.
        if gone.load(Ordering::SeqCst) { return Reading(String::new()); }
        reads.insert(session.into());
        Reading(session.into())
    }
}
impl Drop for Reading { fn drop(&mut self) { READS.lock().unwrap().remove(&self.0); READ_ON.notify_all(); } }

/// The header by which Basalt knows the requests of one session.
const SESSION: &str = "x-session-id";
/// Whether Basalt takes more than one request at a time. Asked again now and then, as it may have been started anew.
fn several() -> bool {
    static KNOWN: Mutex<Option<(Instant, String, bool)>> = Mutex::new(None);
    let base = crate::basalt::base();
    let mut known = KNOWN.lock().unwrap();
    if let Some((at, from, many)) = known.as_ref() { if at.elapsed() < Duration::from_secs(20) && *from == base { return *many; } }
    let many = crate::basalt::basalt_slots().is_ok_and(|s| s.as_array().is_some_and(|s| s.len() > 1));
    *known = Some((Instant::now(), base, many));
    many
}

/// Whether this Basalt was found not to take clips.
static NO_FILMS: AtomicBool = AtomicBool::new(false);
fn without_films(request: &mut Value) {
    for p in request["input"].as_array_mut().into_iter().flatten().filter_map(|i| i.get_mut("output")).filter_map(Value::as_array_mut).flatten().filter(|p| p["type"] == "input_video") {
        *p = json!({"type": "input_text", "text": "[a clip that could not be shown]"});
    }
}

/// How the summary begins that Codex puts after a compaction.
pub const SUMMARY: &str = "Another language model started to solve this problem and produced a summary";
const READ: &str = "[Older than the summary below, and already acted on then. The summary tells what was done since. Wishes for the whole of the work still hold.]";

/// After a compaction the user's messages are still there word for word, the last one right before the summary, where it looks
/// new. A model then did again what had long been done, and threw a running game away for it. So each says that it was read.
/// The user's own words stay as they are. True if the request was changed.
fn mark_read(request: &mut Value) -> bool {
    let Some(items) = request["input"].as_array_mut() else { return false };
    let words = |i: &Value| (i["type"] == "message" && i["role"] == "user").then(|| i["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<String>());
    let Some(summary) = items.iter().rposition(|i| words(i).is_some_and(|w| w.trim_start().starts_with(SUMMARY))) else { return false };
    let mut changed = false;
    for item in &mut items[..summary] {
        // What Codex itself says in the user's name stands in angle brackets, and older summaries speak for themselves.
        if words(item).is_none_or(|w| w.trim_start().starts_with('<') || w.trim_start().starts_with(SUMMARY) || w.contains(READ)) { continue; }
        if let Some(parts) = item["content"].as_array_mut() { parts.push(json!({"type": "input_text", "text": READ})); changed = true; }
    }
    changed
}

/// The size at which Codex compacts a session, in tokens.
static ROOM: AtomicUsize = AtomicUsize::new(0);
pub fn set_room(tokens: usize) {
    ROOM.store(tokens, Ordering::Relaxed);
}

/// Which of the messages that wait to be read, by number and words, are in a request. Only what comes after the last thing the model
/// itself did can be new to it: the same words may stand further up from before.
fn brings(request: &Value, waiting: &[(u64, String)]) -> Vec<u64> {
    let Some(items) = request["input"].as_array() else { return vec![] };
    let own = |i: &Value| i["role"] == "assistant" || i["type"].as_str().is_some_and(|t| t == "reasoning" || t.ends_with("_call"));
    let mut news: Vec<&Value> = items[items.iter().rposition(own).map_or(0, |n| n + 1)..].iter().filter(|i| i["type"] == "message" && i["role"] == "user").collect();
    waiting.iter().filter_map(|(id, words)| {
        let says = |i: &&Value| i["content"].as_array().into_iter().flatten().any(|p| if words.trim().is_empty() { p["type"] == "input_image" } else { p["text"].as_str().is_some_and(|t| t.trim() == words.trim()) });
        // Said twice, it has to be there twice.
        news.remove(news.iter().position(says)?);
        Some(*id)
    }).collect()
}

/// What the screen tools last answered in each session, until the next request.
static ANSWERS: Mutex<BTreeMap<String, Vec<Value>>> = Mutex::new(BTreeMap::new());
/// The answers that were added to the output of a call, oldest first. Codex does not know of them, so they have to be
/// added again to every later request, or the start of the prompt would change.
static ADDED: Mutex<Vec<(String, Vec<Value>)>> = Mutex::new(vec![]);
/// Pictures held for that. More than a session ever keeps, which is 60 and a close-up with each, and about 80 MB.
const HELD: usize = 128;

/// Takes note of an answer of the screen tools in what Codex reports.
pub fn note(line: &str, folder: &Path) {
    if !line.contains("\"mcpToolCall\"") || !line.contains("\"item/completed\"") { return; }
    let Ok(told) = serde_json::from_str::<Value>(line) else { return };
    let (p, item) = (&told["params"], &told["params"]["item"]);
    if told["method"] != "item/completed" || item["type"] != "mcpToolCall" || item["server"] != "computer" { return; }
    let Some(session) = p["threadId"].as_str() else { return };
    // Codex may put the whole answer into a single text.
    let mut content = item["result"]["content"].clone();
    if let Some(inner) = content[0]["text"].as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(|v| v["content"].is_array()) { content = inner["content"].clone(); }
    // It cuts long ones in the middle and says so there.
    let start = content[0]["data"].as_str().map(|d| d.split('…').next().unwrap_or_default().to_string());
    let content = match start {
        Some(s) if s.len() >= 1000 => crate::computer::whole_answer(folder, &s).unwrap_or(Value::Null),
        Some(_) => Value::Null,
        None => content,
    };
    let parts: Vec<Value> = content.as_array().into_iter().flatten().filter_map(|c| match c["type"].as_str()? {
        "image" => Some(json!({"type": "input_image", "image_url": format!("data:{};base64,{}", c["mimeType"].as_str()?, c["data"].as_str()?), "detail": "high"})),
        "text" => Some(json!({"type": "input_text", "text": c["text"]})),
        "video" => Some(json!({"type": "input_video", "video_url": format!("data:{};base64,{}", c["mimeType"].as_str()?, c["data"].as_str()?)})),
        _ => None,
    }).collect();
    let mut answers = ANSWERS.lock().unwrap();
    // Without it, an older picture would pass for the one after this action.
    answers.insert(session.into(), parts);
}

/// How Codex begins the output of a script it did not wait for.
const RUNNING: &str = "Script running with cell ID";
/// An action takes 1 to 2 seconds. After this the model gets the message without a picture, as Codex meant it.
const LONGEST: Duration = Duration::from_secs(4);

/// Puts a message from the user and the picture of the action it came in the middle of back together.
///
/// Codex cuts an action short as soon as the user writes, and asks the model at once: with the message, but without the
/// picture. The model then spent a step on asking for the picture, and went on with its old plan. Measured in a session of
/// 15 minutes by voice: 15 of 34 messages. So the request waits for the action, which that message brings to its end, and
/// its answer goes where it belongs, before the message.
fn rejoin(request: &Value, compacting: bool, longest: Duration) {
    let (Some(session), Some(items), false) = (request["prompt_cache_key"].as_str(), request["input"].as_array(), compacting) else { return };
    let said = |i: &&Value| i["type"] == "message" && i["role"] == "user";
    let news = items.iter().rev().take_while(said).count();
    let Some(cut) = items.len().checked_sub(news + 1).map(|n| &items[n]).filter(|i| news > 0 && first(&i["output"]).is_some_and(|t| t.starts_with(RUNNING))) else { return };
    let Some(id) = cut["call_id"].as_str() else { return };
    // Only a script that does nothing after its one action is over with it. Ticking off a point of the list is none.
    let one = |i: &&Value| i["call_id"] == id && i["input"].as_str().is_some_and(|s| s.matches("tools.").count() == 1 + s.matches("tools.update_plan(").count() && s.contains("tools.mcp__computer__"));
    if !items.iter().any(|i| one(&i)) || ADDED.lock().unwrap().iter().any(|(k, _)| k == id) { return; }
    let began = Instant::now();
    let answer = loop {
        if let Some(a) = ANSWERS.lock().unwrap().remove(session) { break a; }
        if began.elapsed() >= longest { return; }
        thread::sleep(Duration::from_millis(5));
    };
    if !answer.is_empty() { ADDED.lock().unwrap().push((id.into(), answer)); }
}
/// The first words of an output.
fn first(output: &Value) -> Option<&str> { output.as_str().or_else(|| output[0]["text"].as_str()) }

/// Gives the model the last answer of the screen tools if its script did not. Models forget to, and then need a second
/// step just to look. True if the request was changed.
fn pass_on(request: &mut Value, compacting: bool) -> bool {
    let Some(session) = request["prompt_cache_key"].as_str().map(String::from) else { return false };
    let Some(items) = request["input"].as_array_mut() else { return false };
    let is_output = |i: &Value| i["type"].as_str().is_some_and(|t| t.ends_with("_call_output"));
    let answer = ANSWERS.lock().unwrap().remove(&session).filter(|a| !a.is_empty());
    let mut added = ADDED.lock().unwrap();
    let fresh = items.iter().rposition(|i| !is_output(i)).map_or(0, |n| n + 1);
    if let (Some(answer), Some(id), false) = (answer, items.last().filter(|i| is_output(i)).and_then(|i| i["call_id"].as_str()), compacting) {
        let text = |p: &Value| p["text"].as_str().map(String::from);
        let said: Vec<String> = answer.iter().filter_map(text).collect();
        let has_picture = answer.iter().any(|p| p["type"] == "input_image");
        let shown = items[fresh..].iter().any(|i| match &i["output"] {
            Value::String(s) => !has_picture && said.iter().any(|t| s.contains(t)),
            Value::Array(parts) => parts.iter().any(|p| p["type"] == "input_image" || (!has_picture && text(p).is_some_and(|s| said.iter().any(|t| s.contains(t))))),
            _ => false,
        });
        // A clip never comes from the script, as Codex does not know of it.
        let clip = answer.iter().position(|p| p["type"] == "input_video").map(|n| answer[n.saturating_sub(1)..=n].to_vec());
        if !added.iter().any(|(k, _)| k == id) { if !shown { added.push((id.into(), answer)); } else if let Some(clip) = clip { added.push((id.into(), clip)); } }
    }
    // The oldest pictures are let go. Their place stays, so that the count of pictures does not change.
    let kept = |p: &Value| p["type"] == "input_image" && p["image_url"] != "" || p["type"] == "input_video" && p["video_url"] != "";
    let pictures = |parts: &[Value]| parts.iter().filter(|p| kept(p)).count();
    let mut over = added.iter().map(|(_, p)| pictures(p)).sum::<usize>().saturating_sub(HELD);
    for (_, parts) in added.iter_mut() {
        if over == 0 { break; }
        for p in parts.iter_mut().filter(|p| kept(p)) { let k = if p["type"] == "input_video" { "video_url" } else { "image_url" }; p[k] = json!(""); over = over.saturating_sub(1); }
    }
    let mut changed = false;
    for item in items.iter_mut().filter(|i| is_output(i)) {
        let Some((_, parts)) = added.iter().find(|(id, _)| item["call_id"] == id.as_str()) else { continue };
        // With its answer there, a script that was cut short is over, and there is nothing to wait for.
        if first(&item["output"]).is_some_and(|t| t.starts_with(RUNNING)) { item["output"] = json!([{"type": "input_text", "text": "Script completed\nOutput:\n"}]); }
        if let Value::String(s) = &item["output"] { item["output"] = json!([{"type": "input_text", "text": s}]); }
        if let Some(output) = item["output"].as_array_mut() { output.extend(parts.iter().cloned()); changed = true; }
    }
    changed
}

/// Tokens a picture of the screen takes.
const SCREEN: usize = 2000;

/// The most pictures of the screen that a session keeps, and how many go at once.
fn kept(room: usize) -> (usize, usize) { let most = (room * 6 / 10 / SCREEN).clamp(8, 60); (most, most - most / 4) }
/// How many more pictures it takes until old ones go. None for a session that has none.
fn left(request: &Value, room: usize) -> Option<usize> {
    // Those that went have their words in place of the picture.
    let n = request["input"].as_array()?.iter().filter_map(|i| i["output"].as_array()).filter(|p| p.iter().any(|t| t["text"].as_str().is_some_and(|t| t.contains(crate::computer::IN_FRONT)))).count();
    let (most, step) = kept(room);
    (n > 0).then(|| most + n.saturating_sub(most).div_ceil(step) * step + 1 - n)
}

/// Of the pictures one script brings, only the last stays: the others show steps on the way.
///
/// A model that uses the PC gets a picture after every step, and would have to compact after some forty of them. Once
/// they fill six tenths of the room, all but the last quarter go at once. Which ones go depends only on how many there
/// are, so between two clearings the start of the prompt stays the same. A close-up goes with the picture before it.
/// True if the request was changed.
fn forget_pictures(request: &mut Value, room: usize) -> bool {
    let Some(items) = request["input"].as_array_mut() else { return false };
    let mut screens: Vec<Vec<&mut Value>> = vec![];
    let mut changed = false;
    for parts in items.iter_mut().filter_map(|i| i.get_mut("output")).filter_map(Value::as_array_mut) {
        // Other pictures, such as ones the user asked it to look at, have no such line after them.
        let says = |n: usize, what: &str| parts[n]["type"] == "input_image" && parts.get(n + 1).and_then(|t| t["text"].as_str()).is_some_and(|t| t.contains(what));
        let kinds: Vec<(bool, bool)> = (0..parts.len()).map(|n| (says(n, crate::computer::IN_FRONT), says(n, crate::computer::CLOSE_UP) || parts[n]["type"] == "input_video")).collect();
        let mut shown: Vec<Vec<&mut Value>> = vec![];
        for (p, (screen, near)) in parts.iter_mut().zip(kinds) {
            if screen { shown.push(vec![p]); } else if let (true, Some(with)) = (near, shown.last_mut()) { with.push(p); }
        }
        let Some(last) = shown.pop() else { continue };
        for p in shown.into_iter().flatten() {
            *p = json!({"type": "input_text", "text": "[a step on the way; the last picture shows how it ended]"});
            changed = true;
        }
        screens.push(last);
    }
    let (most, step) = kept(room);
    let old = if room == 0 { 0 } else { screens.len().saturating_sub(most).div_ceil(step) * step };
    let gone = || json!({"type": "input_text", "text": "[an older picture of the screen, no longer kept]"});
    for p in screens.into_iter().take(old).flatten() { *p = gone(); }
    // Whatever was let go is never sent as a picture: Basalt refuses the whole request for one without an address.
    for p in items.iter_mut().filter_map(|i| i.get_mut("output")).filter_map(Value::as_array_mut).flatten().filter(|p| p["type"] == "input_image" && p["image_url"] == "" || p["type"] == "input_video" && p["video_url"] == "") {
        *p = gone();
        changed = true;
    }
    changed || old > 0
}

/// Tools stand at the start of a prompt, so a compaction without them would make Basalt read the whole session again.
/// It gets the tools its session last used. True if the request was changed.
fn same_start(request: &mut Value, compacting: bool) -> bool {
    static SEEN: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());
    let Some(session) = request["prompt_cache_key"].as_str().map(String::from) else { return false };
    let mut seen = SEEN.lock().unwrap();
    if !compacting {
        seen.insert(session, request["tools"].clone());
        return false;
    }
    let Some(tools) = seen.get(&session) else { return false };
    request["tools"] = tools.clone();
    if let Some(Value::String(text)) = request["input"].as_array_mut().and_then(|i| i.last_mut()).and_then(|i| i["content"].as_array_mut()).and_then(|c| c.last_mut()).and_then(|p| p.get_mut("text")) {
        text.push_str("\n\nAnswer with the summary as plain text. Do not call any tool.");
    }
    true
}

/// Whether text ends the way a finished sentence, list or quote does.
fn finished(text: &str) -> bool {
    text.trim_end().ends_with(['.', '!', '?', ':', ')', '`', '"', '\'', '*', ']', '|', '}'])
}

fn send(head: &str, body: &[u8]) -> io::Result<TcpStream> {
    let base = crate::basalt::base();
    let host = base.trim_start_matches("http://").split('/').next().unwrap_or_default().to_string();
    let mut basalt = TcpStream::connect(if host.contains(':') { host } else { format!("{host}:80") })?;
    let _ = basalt.set_nodelay(true);
    write!(basalt, "{head}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    basalt.write_all(body)?;
    Ok(basalt)
}

/// The prompt's tokens and the context's, from Basalt's refusal of a prompt that does not fit.
fn too_big(refusal: &str) -> Option<(usize, usize)> {
    let number = |after: &str| -> Option<usize> {
        let rest = &refusal[refusal.find(after)? + after.len()..];
        rest[..rest.find(|c: char| !c.is_ascii_digit())?].parse().ok()
    };
    refusal.contains("context_length_exceeded").then_some(())?;
    Some((number("prompt (")?, number("in the context (")?))
}

/// Tokens a picture is taken to use, in characters of text.
const PICTURE: usize = 4000;

fn size(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(size).sum(),
        Value::Object(o) if o.get("type").is_some_and(|t| t == "input_image") => PICTURE,
        Value::Object(o) => o.get("text").map_or(0, size),
        _ => 0,
    }
}

fn clip(v: &mut Value, most: usize) {
    match v {
        Value::String(s) if s.len() > most + 40 => {
            *s = s.chars().take(most).collect();
            s.push_str("\n[shortened to fit]");
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                if x["type"] == "input_image" {
                    *x = serde_json::json!({"type": "input_text", "text": "[picture]"});
                }
                clip(x, most);
            }
        }
        Value::Object(o) => {
            if let Some(t) = o.get_mut("text") {
                clip(t, most)
            }
        }
        _ => {}
    }
}

/// Cuts a compaction request until it fits, starting with what matters least: the oldest command results, then the
/// oldest commands, then more of both and the remarks. What the user wrote stays whole. False if nothing more can go.
fn shorten(request: &mut Value, have: usize, room: usize) -> bool {
    let Some(items) = request["input"].as_array_mut() else { return false };
    let cost = |i: &Value| ["content", "input", "arguments", "output"].iter().map(|k| size(&i[*k])).sum::<usize>();
    let total: usize = items.iter().map(cost).sum();
    // A sixth of the context is left for the summary.
    let mut over = total.saturating_sub((total as f64 * room as f64 * 0.83 / have.max(1) as f64) as usize);
    let (wanted, last) = (over, items.len().saturating_sub(1));
    for (keys, most) in [(&["output"][..], 300), (&["input", "arguments"][..], 300), (&["output", "input", "arguments", "content"][..], 80)] {
        for item in &mut items[..last] {
            if over == 0 {
                return true;
            }
            if item["role"] == "user" || item["role"] == "developer" {
                continue;
            }
            let before = cost(item);
            for k in keys {
                if let Some(v) = item.get_mut(*k) {
                    clip(v, most);
                }
            }
            over = over.saturating_sub(before.saturating_sub(cost(item)));
        }
    }
    over < wanted
}

fn thought(item: &Value) -> Option<String> {
    if let Some(parts) = item["content"].as_array().filter(|p| !p.is_empty()) {
        return Some(parts.iter().filter_map(|p| p["text"].as_str()).collect());
    }
    // Basalt's own form: base64 of {"text": ...}. Anything else is left alone.
    let raw = STANDARD.decode(item["encrypted_content"].as_str()?.strip_prefix("basalt.r1:")?).ok()?;
    serde_json::from_slice::<Value>(&raw).ok()?["text"].as_str().map(str::to_string)
}

fn tidy(request: &mut Value) -> bool {
    let Some(items) = request["input"].as_array_mut() else { return false };
    let short = |s: &str| s.trim().chars().count() < STUB && !s.trim_end().ends_with(['.', '!', '?']);
    let keep: Vec<bool> = (0..items.len())
        .map(|i| {
            let item = &items[i];
            match item["type"].as_str() {
                Some("reasoning") => !thought(item).is_some_and(|t| short(&t) || !finished(&t)),
                // Only a remark on the way to a command: a short final answer stays.
                Some("message") if item["role"] == "assistant" => {
                    let text: String = item["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect();
                    let working = items.get(i + 1).and_then(|n| n["type"].as_str()).is_some_and(|t| t.ends_with("_call"));
                    !(working && short(&text))
                }
                _ => true,
            }
        })
        .collect();
    let mut kept = keep.iter();
    items.retain(|_| *kept.next().unwrap());
    let mut changed = keep.contains(&false);
    // A longer remark still says something, so it stays and only its loose end is closed.
    for item in items.iter_mut().filter(|i| i["type"] == "message" && i["role"] == "assistant") {
        let Some(Value::String(text)) = item["content"].as_array_mut().and_then(|c| c.last_mut()).and_then(|p| p.get_mut("text")) else { continue };
        if !text.trim().is_empty() && !finished(text) {
            text.truncate(text.trim_end_matches(|c: char| c.is_whitespace() || "—–-,;(+=".contains(c)).len());
            text.push('.');
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    /// The request of 22:29:40 on 2026-12-28, in short.
    #[test]
    fn a_message_in_the_middle_of_an_action_comes_with_its_picture() {
        let call = |id: &str, input: &str| json!({ "type": "custom_tool_call", "call_id": id, "name": "exec", "input": input });
        let running = |id: &str| json!({ "type": "custom_tool_call_output", "call_id": id, "output": "Script running with cell ID 132\nWall time 0.6 seconds\nOutput:\n" });
        let you = json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "We don't have that money." }] });
        let one = "const r = await tools.mcp__computer__click({x:325,y:137});\nfor (const c of r.content) c.type === 'image' ? image(c) : text(c.text);";
        let request = |session: &str, id: &str, input: &str| json!({ "prompt_cache_key": session, "tools": [{}], "input": [call(id, input), running(id), you.clone()] });
        let answer = vec![json!({ "type": "input_image", "image_url": "data:image/jpeg;base64,AA", "detail": "high" }), json!({ "type": "input_text", "text": "Your window. Window in front, which gets the keys: Game" })];
        // The action ends a moment after the request.
        let late = answer.clone();
        let tool = thread::spawn(move || { thread::sleep(Duration::from_millis(120)); ANSWERS.lock().unwrap().insert("rejoin-a".into(), late); });
        let (mut r, began) = (request("rejoin-a", "ra", one), Instant::now());
        rejoin(&r, false, LONGEST);
        assert!(began.elapsed() < Duration::from_secs(2));
        tool.join().unwrap();
        assert!(pass_on(&mut r, false));
        let output = r["input"][1]["output"].clone();
        assert_eq!((output[0]["text"].as_str().unwrap().starts_with("Script completed"), &output[1], &r["input"][2]), (true, &answer[0], &you));
        // A point ticked off in the same script changes nothing about that.
        ANSWERS.lock().unwrap().insert("rejoin-d".into(), answer.clone());
        let mut r = request("rejoin-d", "rd", &format!("await tools.update_plan({{plan:[]}});\n{one}"));
        rejoin(&r, false, Duration::from_millis(40));
        assert!(pass_on(&mut r, false) && r["input"][1]["output"][1] == answer[0]);
        // Every later request says the same, so the start of the prompt stays as it is.
        let mut later = request("rejoin-a", "ra", one);
        later["input"].as_array_mut().unwrap().push(json!({ "type": "message", "role": "assistant", "content": [{ "type": "output_text", "text": "All right." }] }));
        rejoin(&later, false, LONGEST);
        assert!(pass_on(&mut later, false));
        assert_eq!(later["input"][1]["output"], output);
        // A script with more to do is still running, and an action that takes too long is not waited for.
        for (id, input) in [("rb", "await tools.mcp__computer__click({}); await tools.exec_command({});"), ("rc", one)] {
            let mut r = request("rejoin-b", id, input);
            let began = Instant::now();
            rejoin(&r, false, Duration::from_millis(40));
            assert!(began.elapsed() < Duration::from_millis(400) && !pass_on(&mut r, false));
            assert!(r["input"][1]["output"].as_str().unwrap().starts_with(RUNNING));
        }
    }

    use super::*;

    #[test]
    fn a_message_counts_as_read_only_by_a_request_that_brings_it() {
        let said = |t: &str| json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": t}]});
        let (call, out) = (json!({"type": "custom_tool_call", "call_id": "1", "input": "x"}), json!({"type": "custom_tool_call_output", "call_id": "1", "output": "y"}));
        let ask = |items: Vec<Value>| json!({"input": items});
        let waiting = |l: &[&str]| l.iter().enumerate().map(|(n, w)| (n as u64, w.to_string())).collect::<Vec<_>>();
        // The request went out before the message did, and the same words from before do not count.
        assert!(brings(&ask(vec![said("yes"), call.clone(), out.clone()]), &waiting(&["yes"])).is_empty());
        assert_eq!(brings(&ask(vec![said("play"), call.clone(), out.clone(), said("yes ")]), &waiting(&["yes"])), [0]);
        assert_eq!(brings(&ask(vec![call.clone(), said("yes"), out.clone()]), &waiting(&["yes", "yes", "no"])), [0]);
        assert_eq!(brings(&ask(vec![call, out, said("yes"), said("yes")]), &waiting(&["yes", "yes"])), [0, 1]);
        let picture = json!({"type": "message", "role": "user", "content": [{"type": "input_image", "image_url": "x"}]});
        assert_eq!(brings(&ask(vec![picture]), &waiting(&[""])), [0]);
    }
    #[test]
    fn messages_from_before_a_summary_are_marked() {
        let said = |role: &str, t: &str| json!({"type": "message", "role": role, "content": [{"type": "input_text", "text": t}]});
        let summary = said("user", &format!("{SUMMARY} of its thinking process. Ante 5, the run goes on."));
        let picture = json!({"type": "message", "role": "user", "content": [{"type": "input_image", "image_url": "x"}]});
        let start = [said("user", "Keep playing until I stop you."), picture, said("developer", "Rules"), said("user", "<environment_context>x"), said("user", "Continue on a New Run!")];
        // Nothing is touched before the first compaction.
        let mut r = json!({"input": start});
        let before = r.clone();
        assert!(!mark_read(&mut r) && r == before);
        let mut r = json!({"input": start.iter().cloned().chain([summary.clone(), said("assistant", "On it."), said("user", "Stop now.")]).collect::<Vec<_>>()});
        assert!(mark_read(&mut r));
        let last = |n: usize| r["input"][n]["content"].as_array().unwrap().last().unwrap()["text"].clone();
        for n in [0, 1, 4] { assert_eq!(last(n), READ, "{n}"); }
        assert_eq!((&r["input"][4]["content"][0], &r["input"][2], &r["input"][3]), (&start[4]["content"][0], &start[2], &start[3]), "the user's words and Codex's own stay");
        assert_eq!((&r["input"][5], &r["input"][7]), (&summary, &said("user", "Stop now.")), "what comes after the summary is new");
        assert!(!mark_read(&mut r), "once is enough");
    }

    #[test]
    fn compaction_starts_like_its_session() {
        let ask = json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Sum up."}]});
        let mut work = json!({"prompt_cache_key": "a", "tools": [{"name": "exec"}], "input": [ask]});
        assert!(!same_start(&mut work, false));
        let mut other = json!({"prompt_cache_key": "b", "tools": [], "input": [ask]});
        assert!(!same_start(&mut other, true));
        let mut sum = json!({"prompt_cache_key": "a", "tools": [], "input": [ask]});
        assert!(same_start(&mut sum, true));
        assert_eq!(sum["tools"], work["tools"]);
        assert!(sum["input"][0]["content"][0]["text"].as_str().unwrap().starts_with("Sum up.\n"));
    }

    #[test]
    fn oversized_compaction_is_cut_oldest_results_first() {
        let refusal = r#"{"error": {"message": "request exceeds the context window: prompt (200 tokens) leaves no room to answer in the context (100); requests are never truncated", "code": "context_length_exceeded"}}"#;
        assert_eq!(too_big(refusal), Some((200, 100)));
        assert_eq!(too_big("{\"error\": {\"message\": \"bad\"}}"), None);
        let ask = json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "a".repeat(5000)}]});
        let result = |n: usize| json!({"type": "custom_tool_call_output", "call_id": "c", "output": [{"type": "input_text", "text": "é".repeat(n)}]});
        let mut r = json!({"input": [ask, result(5000), result(5000), result(5000), ask]});
        assert!(shorten(&mut r, 200, 150));
        assert_eq!(r["input"][0], ask);
        assert!(size(&r["input"][1]["output"]) < 700);
        assert_eq!(r["input"][3], result(5000));
        assert!(!shorten(&mut json!({"input": [ask, ask]}), 200, 100));
    }

    #[test]
    fn a_long_session_is_summed_up_while_the_work_goes_on() {
        use std::sync::mpsc;
        let summary = "What the user wants and how things stand. ".repeat(9);
        let basalt = TcpListener::bind("127.0.0.1:0").unwrap();
        crate::basalt::basalt_address(format!("http://{}", basalt.local_addr().unwrap())).unwrap();
        let (tell, asked) = mpsc::channel::<Value>();
        let words = summary.clone();
        thread::spawn(move || for client in basalt.incoming().flatten() {
            let (tell, words) = (tell.clone(), words.clone());
            thread::spawn(move || {
                let mut from = BufReader::new(client.try_clone().unwrap());
                let (mut first, mut length, mut named) = (String::new(), 0, String::new());
                from.read_line(&mut first).unwrap();
                loop {
                    let mut l = String::new();
                    if from.read_line(&mut l).unwrap() == 0 || l == "\r\n" { break; }
                    if let Some(n) = l.to_ascii_lowercase().strip_prefix("content-length:") { length = n.trim().parse().unwrap(); }
                    if let Some(n) = l.strip_prefix("x-session-id:") { named = n.trim().into(); }
                }
                let mut body = vec![0; length];
                from.read_exact(&mut body).unwrap();
                let out = if first.contains("/slots") { "[{\"id\":0},{\"id\":1}]".to_string() } else {
                    let mut body: Value = serde_json::from_slice(&body).unwrap();
                    body["named"] = json!(named);
                    let last = body["input"].as_array().unwrap().last().unwrap()["content"][0]["text"].as_str().unwrap_or_default().to_string();
                    tell.send(body).unwrap();
                    if last == "slow" {
                        write!(&client, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\ndata: {{\"type\":\"response.created\"}}\n\n").unwrap();
                        from.get_ref().set_read_timeout(Some(Duration::from_millis(500))).unwrap();
                        let cut = from.read(&mut [0; 1]).is_ok();
                        tell.send(json!({"cut": cut})).unwrap();
                        let _ = write!(&client, "data: {{\"type\":\"response.output_item.added\"}}\n\n");
                        thread::sleep(Duration::from_millis(100));
                        return;
                    }
                    let said = if last.starts_with("Write a handoff") { thread::sleep(Duration::from_millis(300)); words } else { "working".into() };
                    format!("data: {{\"type\":\"response.output_item.added\"}}\n\ndata: {}\n\n", json!({"type": "response.completed", "response": {"output": [{"type": "message", "content": [{"type": "output_text", "text": said}]}]}}))
                };
                let _ = write!(&client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
            });
        });
        let ask = |r: &Value| {
            let mut to = TcpStream::connect(address().trim_start_matches("http://")).unwrap();
            let body = r.to_string();
            write!(to, "POST /v1/responses HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut all = String::new();
            to.read_to_string(&mut all).unwrap();
            all
        };
        set_room(100_000);
        crate::early::used(&json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "summed", "tokenUsage": {"last": {"totalTokens": 80000}}}}).to_string());
        let said = |t: &str| json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": t}]});
        let mut r = json!({"prompt_cache_key": "summed", "stream": true, "tools": [{"name": "t"}], "input": [said("play")]});
        assert!(ask(&r).contains("working"));
        assert_eq!(asked.recv().unwrap()["input"].as_array().unwrap().len(), 1);
        let beside = asked.recv_timeout(Duration::from_secs(5)).expect("the summary begins by itself");
        assert!(beside["input"].as_array().unwrap().len() == 2 && beside["tools"][0]["name"] == "t" && beside["named"] == "summed-summary");
        // The work goes on meanwhile.
        r["input"].as_array_mut().unwrap().push(said("go left"));
        assert!(ask(&r).contains("working"));
        assert_eq!(asked.recv().unwrap()["named"], "summed");
        r["input"].as_array_mut().unwrap().push(said("Summarize"));
        r["tools"] = json!([]);
        let got = ask(&r);
        set_room(0);
        assert!(got.contains(summary.trim()) && got.contains("- The user said: go left") && !got.contains("said: Summarize"), "{got}");
        assert!(asked.recv_timeout(Duration::from_millis(200)).is_err(), "Basalt is not asked again");
        // Codex hangs up while the prompt is read, three times in a row. It is read once, and only the last request goes on.
        let give = |t: &str| {
            let mut to = TcpStream::connect(address().trim_start_matches("http://")).unwrap();
            let body = json!({"prompt_cache_key": "read", "stream": true, "tools": [{"name": "t"}], "input": [said(t)]}).to_string();
            write!(to, "POST /v1/responses HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            to
        };
        let first = give("slow");
        thread::sleep(Duration::from_millis(100));
        drop(first);
        let second = give("never mind");
        thread::sleep(Duration::from_millis(100));
        drop(second);
        let mut last = String::new();
        give("last").read_to_string(&mut last).unwrap();
        assert!(last.contains("working"));
        let got: Vec<Value> = std::iter::from_fn(|| asked.recv_timeout(Duration::from_millis(200)).ok()).collect();
        assert_eq!(got.iter().map(|b| b["cut"].as_bool().map_or_else(|| b["input"][0]["content"][0]["text"].as_str().unwrap().to_string(), |c| c.to_string())).collect::<Vec<_>>(), ["slow", "false", "last"]);
    }
    /// Stands between a trial and a real Basalt at BASALT, until its input ends. Every line of it is a report of Codex, or a number,
    /// which is the size a session may have.
    #[test]
    #[ignore = "needs a Basalt with a model"]
    fn a_relay_for_a_trial() {
        crate::basalt::basalt_address(std::env::var("BASALT").unwrap()).unwrap();
        eprintln!("RELAY {}", address());
        for line in std::io::stdin().lines().map_while(Result::ok) {
            match line.trim().parse() { Ok(n) => set_room(n), Err(_) => crate::early::used(&line) }
        }
    }
    #[test]
    fn old_pictures_go_many_at_a_time() {
        let shows = |n: usize| json!({"input": (0..n).map(|_| json!({"output": [{"type": "input_text", "text": crate::computer::IN_FRONT}]})).collect::<Vec<_>>()});
        assert_eq!([0, 10, 24, 25, 42, 43].map(|n| super::left(&shows(n), 80_000)), [None, Some(15), Some(1), Some(18), Some(1), Some(18)]);
        let look = |n: usize| json!({"type": "custom_tool_call_output", "call_id": n, "output": [{"type": "input_text", "text": "Script completed"}, {"type": "input_image", "image_url": n}, {"type": "input_text", "text": format!("Screen 1 of 1, 9 x 9 pixels. {} x", crate::computer::IN_FRONT)}]});
        let photo = json!({"type": "custom_tool_call_output", "call_id": "p", "output": [{"type": "input_image", "image_url": "photo"}]});
        // Which pictures are left after so many looks, with a room for 24 of them.
        let left = |n: usize| {
            let mut r = json!({"input": std::iter::once(photo.clone()).chain((0..n).map(look)).collect::<Vec<_>>()});
            assert_eq!(forget_pictures(&mut r, 80_000), n > 24);
            assert_eq!(r["input"][0], photo);
            r["input"].as_array().unwrap()[1..].iter().filter_map(|i| i["output"][1]["image_url"].as_u64()).collect::<Vec<_>>()
        };
        assert_eq!(left(24), (0..24).collect::<Vec<_>>());
        assert_eq!(left(25), (18..25).collect::<Vec<_>>());
        assert_eq!(left(42), (18..42).collect::<Vec<_>>());
        assert_eq!(left(43), (36..43).collect::<Vec<_>>());
        // Of several in one answer only the last stays.
        let mut r = json!({"input": [look(1)]});
        let more = look(2)["output"].as_array().unwrap()[1..].to_vec();
        r["input"][0]["output"].as_array_mut().unwrap().extend(more);
        assert!(forget_pictures(&mut r, 80_000));
        assert_eq!((&r["input"][0]["output"][1]["type"], &r["input"][0]["output"][3]["image_url"]), (&json!("input_text"), &json!(2)));
        assert!(!forget_pictures(&mut r, 80_000));
        assert!(!forget_pictures(&mut json!({"input": (0..99).map(look).collect::<Vec<_>>()}), 0));
    }

    #[test]
    fn a_forgotten_picture_is_passed_on() {
        let folder = std::env::temp_dir().join(format!("tephra-answers-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let line = |n: usize| format!("Screen 1 of 1, 9 x 9 pixels. {} {n}", crate::computer::IN_FRONT);
        // What Codex reports, with the picture cut in the middle, and the whole answer in the file of the screen tools.
        let act = |session: &str, n: usize| {
            let data = format!("{}{n:04}{}", "A".repeat(1000), "B".repeat(3000));
            let mut whole = json!([{"type": "image", "mimeType": "image/jpeg", "data": data}, {"type": "text", "text": line(n)}]);
            // The long session gets a close-up with every picture.
            if session == "long" { whole.as_array_mut().unwrap().extend([json!({"type": "image", "mimeType": "image/jpeg", "data": format!("near{n}")}), json!({"type": "text", "text": format!("The second picture {}", crate::computer::CLOSE_UP)})]); }
            std::fs::write(folder.join("answer-1.json"), whole.to_string()).unwrap();
            let cut = json!({"content": [{"type": "image", "mimeType": "image/jpeg", "data": format!("{}…2000 chars truncated…{}", &data[..1500], &data[3500..])}, {"type": "text", "text": line(n)}]}).to_string();
            note(&json!({"method": "item/completed", "params": {"threadId": session, "item": {"type": "mcpToolCall", "server": "computer", "result": {"content": [{"type": "text", "text": cut}]}}}}).to_string(), &folder);
            format!("data:image/jpeg;base64,{data}")
        };
        let call = |id: &str| json!({"type": "custom_tool_call", "call_id": id, "name": "exec", "input": "x"});
        let out = |id: &str, output: Value| json!({"type": "custom_tool_call_output", "call_id": id, "output": output});
        let ask = |session: &str, items: Vec<Value>| json!({"prompt_cache_key": session, "input": items});

        // It goes to its own session only, and is there again in the next request.
        let (one, two) = (act("one", 1), act("two", 2));
        let mut r = ask("one", vec![call("a"), out("a", json!("Script completed"))]);
        assert!(pass_on(&mut r, false));
        assert_eq!(r["input"][1]["output"], json!([{"type": "input_text", "text": "Script completed"}, {"type": "input_image", "image_url": one, "detail": "high"}, {"type": "input_text", "text": line(1)}]));
        let mut later = ask("one", vec![call("a"), out("a", json!("Script completed")), call("b"), out("b", json!("files"))]);
        assert!(pass_on(&mut later, false));
        assert_eq!((&later["input"][1], &later["input"][3]), (&r["input"][1], &out("b", json!("files"))));

        // One the script did pass on is not added again.
        let shown = out("c", json!([{"type": "input_image", "image_url": two}, {"type": "input_text", "text": line(2)}]));
        let mut r = ask("two", vec![call("c"), shown.clone()]);
        assert!(!pass_on(&mut r, false));
        assert_eq!(r["input"][1], shown);
        // The clip that belongs to it is added all the same, as Codex never saw it, and goes together with its picture.
        let film = |n: usize| json!([{"type": "image", "mimeType": "image/jpeg", "data": format!("{}{n:04}", "A".repeat(1000))}, {"type": "text", "text": line(n)}, {"type": "text", "text": crate::clip::CLIP}, {"type": "video", "mimeType": "video/avi", "data": "UklGRg"}]);
        std::fs::write(folder.join("answer-1.json"), film(7).to_string()).unwrap();
        note(&json!({"method": "item/completed", "params": {"threadId": "film", "item": {"type": "mcpToolCall", "server": "computer", "result": {"content": [{"type": "image", "mimeType": "image/jpeg", "data": format!("{}…x…", "A".repeat(1000))}, {"type": "text", "text": line(7)}]}}}}).to_string(), &folder);
        let mut r = ask("film", vec![call("f"), out("f", json!([{"type": "input_image", "image_url": "x"}, {"type": "input_text", "text": line(7)}]))]);
        assert!(pass_on(&mut r, false));
        assert_eq!(r["input"][1]["output"].as_array().unwrap()[2..], [json!({"type": "input_text", "text": crate::clip::CLIP}), json!({"type": "input_video", "video_url": "data:video/avi;base64,UklGRg"})]);
        without_films(&mut r);
        assert_eq!(r["input"][1]["output"][3]["type"], "input_text");
        // A compaction gets none, and none is left for later.
        act("two", 3);
        assert!(!pass_on(&mut ask("two", vec![call("d"), out("d", json!("x"))]), true));
        assert!(!pass_on(&mut ask("two", vec![call("d"), out("d", json!("x"))]), false));
        // An answer in words, such as a refusal, is passed on too.
        note(&json!({"method": "item/completed", "params": {"threadId": "two", "item": {"type": "mcpToolCall", "server": "computer", "result": {"content": [{"type": "text", "text": "Nothing was typed."}]}}}}).to_string(), &folder);
        let mut r = ask("two", vec![call("e"), out("e", json!("Script completed"))]);
        assert!(pass_on(&mut r, false));
        assert_eq!(r["input"][1]["output"][1]["text"], "Nothing was typed.");

        // However long it goes on, no more than HELD are kept in memory, and what was sent once stays the same.
        let mut items = vec![];
        let mut before: Option<Value> = None;
        for n in 10..120 {
            act("long", n);
            items.extend([call(&format!("l{n}")), out(&format!("l{n}"), json!("ok"))]);
            let mut r = ask("long", items.clone());
            pass_on(&mut r, false);
            forget_pictures(&mut r, 200_000);
            assert!(!r["input"].as_array().unwrap().iter().any(|i| i["output"].as_array().is_some_and(|o| o.iter().any(|p| p["image_url"] == ""))));
            assert!(ADDED.lock().unwrap().iter().flat_map(|(_, p)| p).filter(|p| p["type"] == "input_image" && p["image_url"] != "").count() <= HELD);
            if let Some(b) = before.replace(r["input"].clone()) {
                let same = b.as_array().unwrap().iter().zip(r["input"].as_array().unwrap()).all(|(a, b)| a == b);
                // Only a clearing of many at once may change it: with room for 60, at the 61st and the 106th.
                assert_eq!(same, n != 70 && n != 115, "{n}");
            }
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn cut_off_text_goes() {
        let think = |t: &str| json!({"type": "reasoning", "summary": [], "encrypted_content": format!("basalt.r1:{}", STANDARD.encode(json!({"text": t}).to_string()))});
        let say = |t: &str| json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": t}]});
        let ask = json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Go"}]});
        let call = json!({"type": "custom_tool_call", "call_id": "c", "name": "exec", "input": "x"});
        let long = "The rear axle is used as the centre, so boxes overlap by half a length.";
        let foreign = json!({"type": "reasoning", "summary": [], "encrypted_content": "gAAAA"});
        let mut r = json!({"input": [ask, think("Vehicle"), say("Vehicle"), call, think(long), say(long), call, foreign, say("Done.")]});
        assert!(tidy(&mut r));
        assert_eq!(r["input"], json!([ask, call, think(long), say(long), call, foreign, say("Done.")]));
        assert!(!tidy(&mut r));
        let mut r = json!({"input": [think("The turn lanes 897 and 898 start at z=733.9 (junction 8 +"), say("Both turn lanes start at the same point (−402.95, 574) —"), call]});
        assert!(tidy(&mut r));
        assert_eq!(r["input"], json!([say("Both turn lanes start at the same point (−402.95, 574)."), call]));
        assert!(!tidy(&mut r));
    }
}
