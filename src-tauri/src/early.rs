//! Writes the summary of a long session before Codex asks for it, while the model goes on working.
//!
//! Codex compacts a session that is almost full: the model writes a summary, about 30 seconds long, and does and hears
//! nothing else meanwhile. Basalt with `max-running` 2 or more can write it beside the work, from the history it already
//! holds. What happens until Codex asks is then added below it in short. With `max-running` 1 everything stays as it was.
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Tokens before the limit at which the writing begins. A step of a model that uses the PC takes 2 to 3 seconds and about 2100
/// tokens, and the writing 30 seconds, or longer beside the work.
const AHEAD: usize = 40_000;
const STEP: usize = 2_100;
/// Steps by which the limit may come earlier than expected.
const SPARE: usize = 3;
/// So many entries later a summary is too old, and is written anew.
const OLD: usize = 150;
/// A summary longer than this, in characters, fills the session so much that the next one is soon due. It is then shortened once.
/// Measured on 2026-12-29: 28,000 to 42,000 characters, and a new summary every 4 to 7 minutes instead of every 40.
const LONG: usize = 9_000;
/// The most characters that are added below it. What the user said always stays.
const BELOW: usize = 5_000;
const SHORTEN: &str = "Shorten this handoff to 600 to 900 words. Keep what the user wants, how things stand now, what was learnt about how the programs behave, and what comes next. \
Drop what is over and done. Answer with the text alone. Do not call any tool.\n\n";
/// The longest that Codex waits for one that is still being written.
const LONGEST: Duration = Duration::from_secs(90);

const ASK: &str = "Write a handoff of this whole conversation now, as plain text, for a model that goes on with the work and knows only what you write. \
Name what the user wants, with every wish that still holds, in their own words where the wording matters. Then: what was done, what was decided and why, \
how things stand at this moment, the names, numbers, places and file paths that are needed, how the programs in use behave, what was tried and failed, and what comes next. \
Be exact and leave out what no longer matters. Write 600 to 900 words, never more: an earlier summary that is in here gets shorter with every time, and only what still helps stays. The work goes on while you write, and what happens after this message is added below your text. \
Answer with the text alone. Do not call any tool.";
const SINCE: &str = "What happened while this summary was being written, oldest first. Where it differs from the summary, this is newer:";

type Text = Arc<(Mutex<Option<Option<String>>>, Condvar)>;
struct Early { marks: Vec<u64>, text: Text }
static EARLY: Mutex<BTreeMap<String, Early>> = Mutex::new(BTreeMap::new());
/// How many tokens each session last took.
static USED: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
/// How many more pictures each session could take at its last request.
static LEFT: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

/// Takes note of the size of a session in what Codex reports.
pub fn used(line: &str) {
    if !line.contains("\"thread/tokenUsage/updated\"") { return; }
    let Ok(told) = serde_json::from_str::<Value>(line) else { return };
    let p = &told["params"];
    if let (Some(session), Some(n)) = (p["threadId"].as_str(), p["tokenUsage"]["last"]["totalTokens"].as_u64()) { USED.lock().unwrap().insert(session.into(), n as usize); }
}

fn mark(item: &Value) -> u64 {
    let mut h = DefaultHasher::new();
    for k in ["type", "role", "call_id", "input", "arguments"] { item[k].as_str().hash(&mut h); }
    item["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).for_each(|t| t.hash(&mut h));
    h.finish()
}
/// What stands for each entry of a request as Codex sent it.
pub fn marks(request: &Value) -> Vec<u64> { request["input"].as_array().into_iter().flatten().map(mark).collect() }

/// Whether the session will reach its limit soon. Old pictures are let go many at a time, after `left` more of them, and
/// where that comes first the session gets shorter again instead.
fn soon(used: usize, limit: usize, left: Option<usize>) -> bool {
    // Codex counts the next picture before it is sent, and a step may be longer than most. In a play test on 2026-12-29 it asked at
    // 60,062 of 62,000 tokens, three pictures before old ones would have gone.
    limit > 0 && used + AHEAD.min(limit * 35 / 100) >= limit && left.is_none_or(|n| used + (n + SPARE) * STEP >= limit)
}

/// Whether to begin a summary after this request. `marks` are those of the request.
pub fn wanted(session: &str, marks: &[u64], limit: usize, left: Option<usize>) -> bool {
    let used = USED.lock().unwrap().get(session).copied().unwrap_or(0);
    // Pictures that went with this very request are still in the size, which is the one after the last answer.
    if left.is_some_and(|n| LEFT.lock().unwrap().insert(session.into(), n).is_some_and(|before| n > before)) {
        // The next answer tells the new one. Until then this request may be cut short and come again.
        USED.lock().unwrap().remove(session);
        return false;
    }
    if !soon(used, limit, left) { return false; }
    let early = EARLY.lock().unwrap();
    !early.get(session).is_some_and(|e| marks.starts_with(&e.marks) && marks.len() - e.marks.len() < OLD)
}

/// Begins the summary of what `request` holds. `send` gives it to Basalt and returns what comes back.
pub fn begin<R: Read>(session: &str, marks: Vec<u64>, mut request: Value, send: impl Fn(&[u8]) -> io::Result<R> + Send + 'static) {
    let text = Text::default();
    EARLY.lock().unwrap().insert(session.into(), Early { marks, text: text.clone() });
    std::thread::spawn(move || {
        let says = |text: String| json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]});
        let ask = |request: &Value| -> Option<String> {
            let mut all = vec![];
            send(&serde_json::to_vec(request).ok()?).ok()?.read_to_end(&mut all).ok()?;
            written(&all)
        };
        if let Some(items) = request["input"].as_array_mut() { items.push(says(ASK.into())); }
        let mut words = ask(&request);
        if let Some(long) = words.as_ref().filter(|w| w.len() > LONG) {
            request["input"] = json!([says(format!("{SHORTEN}{long}"))]);
            if let Some(short) = ask(&request).filter(|s| s.len() < long.len()) { words = Some(short); }
        }
        *text.0.lock().unwrap() = Some(words);
        text.1.notify_all();
    });
}

/// The words of a finished answer. None if it was cut off, refused, or is a call instead.
fn written(answer: &[u8]) -> Option<String> {
    // Pieces of a chunked answer may split a line, so they are put together first.
    let at = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let (head, mut rest) = (String::from_utf8_lossy(&answer[..at]).to_ascii_lowercase(), &answer[at + 4..]);
    if !head.lines().next()?.contains(" 200") { return None; }
    let mut body = vec![];
    if head.contains("transfer-encoding: chunked") {
        while let Some(n) = rest.windows(2).position(|w| w == b"\r\n") {
            let size = usize::from_str_radix(std::str::from_utf8(&rest[..n]).ok()?.split(';').next()?.trim(), 16).ok()?;
            if size == 0 { break; }
            body.extend_from_slice(rest.get(n + 2..n + 2 + size)?);
            rest = rest.get(n + 4 + size..)?;
        }
    } else { body.extend_from_slice(rest); }
    let done = String::from_utf8_lossy(&body).lines().filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data:")?.trim()).ok()).find(|e| e["type"] == "response.completed")?;
    let items = done["response"]["output"].as_array()?;
    if items.iter().any(|i| i["type"].as_str().is_some_and(|t| t.ends_with("_call"))) { return None; }
    let words: String = items.iter().filter(|i| i["type"] == "message").filter_map(|i| i["content"].as_array()).flatten().filter_map(|p| p["text"].as_str()).collect();
    (words.trim().len() > 200).then(|| words.trim().to_string())
}

fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most { line } else { line.chars().take(most).collect::<String>() + "…" }
}
/// What happened in these entries, one line each.
fn since(items: &[Value]) -> String {
    let words = |v: &Value| match v {
        Value::String(s) => s.clone(),
        v => v.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(" "),
    };
    let lines: Vec<(bool, String)> = items.iter().filter_map(|i| {
        let kind = i["type"].as_str()?;
        let (who, said, most) = match kind {
            "message" if i["role"] == "user" => ("The user said", words(&i["content"]), 2000),
            "message" if i["role"] == "assistant" => ("You said", words(&i["content"]), 600),
            "reasoning" => ("You thought", words(&i["content"]), 200),
            k if k.ends_with("_call") => ("You did", i["input"].as_str().or(i["arguments"].as_str()).unwrap_or_default().trim_start_matches("const r = await ").split("; for (const c of").next().unwrap_or_default().into(), 200),
            // What comes with every picture says nothing without it.
            k if k.ends_with("_output") => ("It answered", words(&i["output"]).split(crate::computer::IN_FRONT).next().unwrap_or_default().split("Your window by itself").next().unwrap_or_default().trim_start_matches("Script completed").into(), 200),
            _ => return None,
        };
        // What Codex itself says in the user's name stands in angle brackets.
        if said.trim().is_empty() || who == "The user said" && said.trim_start().starts_with('<') { return None; }
        Some((who == "The user said", format!("- {who}: {}", short(&said, most))))
    }).collect();
    // The newest matter most.
    let mut room = BELOW;
    let mut kept: Vec<&str> = lines.iter().rev().filter(|(user, l)| { let fits = l.len() < room; if fits { room -= l.len(); } else { room = 0; } fits || *user }).map(|(_, l)| l.as_str()).collect();
    kept.reverse();
    kept.join("\n")
}

/// The summary for a compaction, if one was begun for this session. `marks` and `items` are those of Codex's request, whose last
/// entry asks for the summary. Waits for one that is still being written: it has less left to write than a new one.
pub fn ready(session: &str, marks: &[u64], items: &[Value]) -> Option<String> {
    let early = EARLY.lock().unwrap().remove(session)?;
    let upto = early.marks.len();
    if upto >= marks.len() || marks.len() - upto > OLD + 30 || !marks.starts_with(&early.marks) { return None; }
    let guard = early.text.0.lock().unwrap();
    let (guard, _) = early.text.1.wait_timeout_while(guard, LONGEST, |t| t.is_none()).unwrap();
    let words = guard.clone().flatten()?;
    let more = since(items.get(upto..items.len() - 1)?);
    Some(if more.is_empty() { words } else { format!("{words}\n\n{SINCE}\n{more}") })
}

/// Answers Codex with a summary as if Basalt had just written it.
pub fn answer(to: &mut impl Write, words: &str, used: usize) -> io::Result<()> {
    let item = json!({"type": "message", "id": "msg_early", "role": "assistant", "status": "completed", "content": [{"type": "output_text", "text": words, "annotations": []}]});
    let out = words.len() / 4;
    let mut body = String::new();
    for e in [
        json!({"type": "response.created", "response": {"id": "resp_early"}}),
        json!({"type": "response.output_item.added", "output_index": 0, "item": item}),
        json!({"type": "response.output_item.done", "output_index": 0, "item": item}),
        json!({"type": "response.completed", "response": {"id": "resp_early", "status": "completed", "output": [item], "usage": {"input_tokens": used, "output_tokens": out, "total_tokens": used + out}}}),
    ] { body += &format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap_or_default()); }
    write!(to, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}
pub fn size(session: &str) -> usize { USED.lock().unwrap().get(session).copied().unwrap_or(0) }

#[cfg(test)]
mod tests {
    use super::*;
    fn said(role: &str, text: &str) -> Value { json!({"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]}) }
    fn served(words: &str) -> Vec<u8> {
        let body = format!("data: {}\n\n", json!({"type": "response.completed", "response": {"output": [{"type": "reasoning"}, {"type": "message", "content": [{"type": "output_text", "text": words}]}]}}));
        let (a, b) = body.split_at(70);
        format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len()).into_bytes()
    }

    #[test]
    fn it_begins_once_the_limit_comes_before_old_pictures_go() {
        // The sizes before a summary on 2026-12-29: at 82 thousand 11 pictures were left, and at 110 they went instead.
        assert!(!soon(60_000, 118_000, None) && soon(80_000, 118_000, None) && soon(80_000, 118_000, Some(30)));
        assert!(!soon(95_000, 118_000, Some(7)), "it gets shorter again first");
        assert!(soon(51_500, 62_000, Some(3)), "Codex asks a little before its limit");
        assert!(!soon(95_000, 0, None));
    }

    #[test]
    fn a_summary_is_ready_with_what_came_after_it() {
        let long = "The user plays a game. ".repeat(20);
        let mut request = json!({"input": [said("user", "play"), {"type": "custom_tool_call", "call_id": "c1", "input": "x"}, {"type": "custom_tool_call_output", "call_id": "c1", "output": "ok"}]});
        used(&json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "e1", "tokenUsage": {"last": {"totalTokens": 90000}}}}).to_string());
        assert!(wanted("e1", &marks(&request), 118_000, None) && !wanted("e2", &marks(&request), 118_000, None));
        let (tell, told) = std::sync::mpsc::channel();
        let answered = served(&long);
        begin("e1", marks(&request), request.clone(), move |b| { tell.send(b.to_vec()).unwrap(); std::thread::sleep(Duration::from_millis(100)); Ok(io::Cursor::new(answered.clone())) });
        let asked: Value = serde_json::from_slice(&told.recv().unwrap()).unwrap();
        assert!(asked["input"].as_array().unwrap().len() == 4 && asked["input"][3]["content"][0]["text"] == ASK);
        assert!(!wanted("e1", &marks(&request), 118_000, None), "one at a time");
        used(&json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "e5", "tokenUsage": {"last": {"totalTokens": 105_000}}}}).to_string());
        assert!(!wanted("e5", &[1], 118_000, Some(1)) && !wanted("e5", &[1], 118_000, Some(27)), "old pictures just went");
        assert!(!wanted("e5", &[1], 118_000, Some(27)), "nor when that request comes again");
        let items = request["input"].as_array_mut().unwrap();
        items.extend([said("user", "<environment_context>"), said("user", "go left"), json!({"type": "custom_tool_call", "call_id": "c2", "input": "const r = await tools.mcp__computer__press({keys:\"a\"}); for (const c of r.content) x"}), said("user", "Summarize")]);
        let words = ready("e1", &marks(&request), request["input"].as_array().unwrap()).unwrap();
        assert_eq!(words, format!("{}\n\n{SINCE}\n- The user said: go left\n- You did: tools.mcp__computer__press({{keys:\"a\"}})", long.trim()));
        assert!(ready("e1", &marks(&request), request["input"].as_array().unwrap()).is_none(), "it is used once");
        let mut out = vec![];
        answer(&mut out, &words, 90_000).unwrap();
        assert_eq!(written(&out).as_deref(), Some(words.as_str()));
    }

    #[test]
    fn a_long_one_is_shortened() {
        let (long, brief) = ("A long story. ".repeat(900), "What still helps. ".repeat(30));
        let a = json!({"input": [said("user", "one")]});
        let (l, b) = (served(&long), served(&brief));
        begin("e6", marks(&a), a.clone(), move |asked| Ok(io::Cursor::new(if String::from_utf8_lossy(asked).contains("Shorten this handoff") { b.clone() } else { l.clone() })));
        let mut items = vec![said("user", "one"), said("user", "never sell the car")];
        items.extend((0..80).map(|n| said("assistant", &format!("Step {n} of many, with some words about it, so that all of them together are too much"))));
        items.push(said("user", "Summarize"));
        let request = json!({"input": items});
        let words = ready("e6", &marks(&request), &items).unwrap();
        assert!(words.starts_with(brief.trim()) && words.len() < brief.len() + BELOW + 600, "{}", words.len());
        assert!(words.contains("never sell the car") && words.contains("Step 79 ") && !words.contains("Step 3 "));
    }

    #[test]
    fn one_that_does_not_fit_is_left() {
        let (a, b) = (json!({"input": [said("user", "one")]}), json!({"input": [said("user", "two"), said("user", "Summarize")]}));
        begin("e3", marks(&a), a, |_| Ok(io::Cursor::new(served(&"w ".repeat(300)))));
        assert!(ready("e3", &marks(&b), b["input"].as_array().unwrap()).is_none(), "another history");
        let c = json!({"input": [said("user", "two")]});
        begin("e4", marks(&c), c, |_| Err::<io::Cursor<Vec<u8>>, _>(io::Error::other("gone")));
        assert!(ready("e4", &marks(&b), b["input"].as_array().unwrap()).is_none(), "Codex then gets its summary from Basalt, as before");
        assert!(written(b"HTTP/1.1 400 Bad Request\r\n\r\n{}").is_none() && written(&served("too short")).is_none());
    }
}
