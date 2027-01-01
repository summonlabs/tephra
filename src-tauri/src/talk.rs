//! Reads answers aloud with a voice of its own, on the processor of this PC: Phonon (gradium-ai/xn-ptts), English. The window plays the sound.
//! A voice is one small file. Tephra brings five, and the user may add others.

use crate::{engines::download, voice::voice_dir};
use ptts::{checkpoint::{Checkpoint, ResolveOptions}, preprocess::Lang, synth::{DeviceKind, Quant, SpeechOptions, Synth}};
use serde::Serialize;
use sha2::Sha256;
use std::{fs, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex}, time::{Duration, Instant}};
use tauri::{ipc::{Channel, InvokeResponseBody}, AppHandle};

const MODEL: &str = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/";
const VOICES: &str = "https://huggingface.co/gradium/phonon-voices/resolve/6eb682034a8b7ddf8b0cc14664975b93f1bcb403/voices/";
/// The name here, where it comes from, and its checksum. The large one is last, so that little is lost if the connection breaks early.
const FILES: [(&str, &str, &str, &str); 8] = [
    ("config.json", MODEL, "config.json", "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85"),
    ("tokenizer.json", MODEL, "tokenizer.json", "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936"),
    ("voices/Imogen.safetensors", VOICES, "gDT1nz7Ie36ZhL-C.safetensors", "1980ab3c35fa98a25b5f3b5e643fd852e14ca8a12a4a26b06aaf1abf2a8c68b1"),
    ("voices/Easton.safetensors", VOICES, "LMDIYE0Oa377Qh6Z.safetensors", "45c582673cb20edb04ddcca2b5a8865ddfb0a82599efadb269021e87d20fbdd4"),
    ("voices/Zoey.safetensors", VOICES, "NbpkqMVS3CJeq2j8.safetensors", "97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23"),
    ("voices/Toby.safetensors", VOICES, "dME3IWyZBvmh1n1q.safetensors", "09ab315c7f4b72b4d71e66cb756184cedfb1f14d222d096e115bf95bfe7b29dc"),
    ("voices/Edwin.safetensors", VOICES, "zUCxzrOrugTSis03.safetensors", "ff1d0735b8b45710462b1d1f846da040f970c6eb62c7c2f36dbfb8e5bde74f1e"),
    ("model.q8.gguf", MODEL, "model.q8.gguf", "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae"),
];
/// The model and its voices are forgotten after so long without a word.
const IDLE: Duration = Duration::from_secs(300);
/// A voice file is 250 KB. Anything much larger is something else.
const LARGEST: u64 = 2_000_000;

#[derive(Serialize)]
pub struct Talker { name: String, own: bool }
#[derive(Serialize)]
pub struct TalkInfo { ready: bool, voices: Vec<Talker>, new: Vec<&'static str> }

struct Loaded { synth: Arc<Synth>, used: Instant }
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);
/// The number of the last thing to say. An older one stops when it sees another.
static TURN: AtomicU64 = AtomicU64::new(0);

fn dir(app: &AppHandle) -> Result<PathBuf, String> { Ok(voice_dir(app)?.join("talk")) }
fn brought(name: &str) -> bool { FILES.iter().any(|f| f.0.strip_prefix("voices/").and_then(|f| f.strip_suffix(".safetensors")) == Some(name)) }

fn info(dir: &Path) -> TalkInfo {
    let mut voices: Vec<Talker> = fs::read_dir(dir.join("voices")).into_iter().flatten().flatten().filter_map(|e| {
        let p = e.path();
        (p.extension()? == "safetensors").then(|| p.file_stem().map(|s| s.to_string_lossy().into_owned())).flatten()
    }).map(|name| Talker { own: !brought(&name), name }).collect();
    // Who fetched them before a voice was added here goes on with the ones they have, and is offered the new one.
    let ready = !voices.is_empty() && FILES.iter().filter(|f| !f.0.starts_with("voices/")).all(|f| dir.join(f.0).is_file());
    let new = FILES.iter().filter(|f| ready && !dir.join(f.0).is_file()).filter_map(|f| f.0.strip_prefix("voices/")?.strip_suffix(".safetensors")).collect();
    // Tephra's own in their order, then the user's own by name.
    let place = |t: &Talker| FILES.iter().position(|f| f.0.contains(&format!("/{}.", t.name))).filter(|_| !t.own).unwrap_or(FILES.len());
    voices.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    TalkInfo { ready, voices, new }
}

/// Whether these bytes are a voice of this model: one table of the right size with plain numbers in it.
fn fits(b: &[u8]) -> bool {
    let Some(head) = b.get(..8).map(|n| u64::from_le_bytes(n.try_into().unwrap_or_default()) as usize).filter(|n| *n < 100_000) else { return false };
    let Some(about) = b.get(8..8 + head).and_then(|h| serde_json::from_slice::<serde_json::Value>(h).ok()) else { return false };
    let (t, rest) = (&about["speaker_wavs"], &b[8 + head..]);
    let (Some(shape), Some([from, to])) = (t["shape"].as_array(), t["data_offsets"].as_array().map(|o| [o.first().and_then(|n| n.as_u64()), o.get(1).and_then(|n| n.as_u64())])) else { return false };
    let size: Option<Vec<u64>> = shape.iter().map(|n| n.as_u64()).collect();
    let Some([1, 512, long]) = size.as_deref() else { return false };
    let (Some(from), Some(to)) = (from, to) else { return false };
    t["dtype"] == "F32" && (1..=1000).contains(long) && from <= to && to - from == 512 * long * 4 && rest.len() as u64 >= to
        && rest[from as usize..to as usize].chunks_exact(4).all(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]).is_finite())
}
/// A name for the list and for the file, from the name of the file the user picked.
fn named(path: &Path, taken: impl Fn(&str) -> bool) -> String {
    let plain: String = path.file_stem().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_alphanumeric() || " -_'".contains(c) { c } else { ' ' }).collect();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let first: String = if words.is_empty() { "My voice".into() } else { words.chars().take(40).collect::<String>().trim().into() };
    (1..).map(|n| if n == 1 { first.clone() } else { format!("{first} {n}") }).find(|n| !taken(n)).unwrap_or(first)
}

fn forget() { *LOADED.lock().unwrap_or_else(|e| e.into_inner()) = None; }
fn synth(dir: &Path) -> Result<Arc<Synth>, String> {
    let mut held = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = held.as_mut() { l.used = Instant::now(); return Ok(l.synth.clone()); }
    let bad = |e: ptts::Error| format!("The voice did not start: {e}");
    // A model at work on the processor beside it keeps the larger part. The library's own switch for this is a variable that every program
    // started later would inherit, so its threads are made here. Nothing else in Tephra uses this pool, and a second call changes nothing.
    let _ = rayon::ThreadPoolBuilder::new().num_threads(4).thread_name(|n| format!("voice {n}")).build_global();
    let c = Checkpoint::resolve(dir, ResolveOptions { quant: Quant::Q80, weights: None }).map_err(bad)?;
    let mut synth = c.builder(Lang::En).device(DeviceKind::Cpu).build().map_err(bad)?;
    for v in info(dir).voices { if let Err(e) = synth.add_voice_file(&v.name, &dir.join("voices").join(format!("{}.safetensors", v.name))) { eprintln!("voice {}: {e}", v.name); } }
    let synth = Arc::new(synth);
    *held = Some(Loaded { synth: synth.clone(), used: Instant::now() });
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(20));
        let mut held = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        match held.as_ref() { Some(l) if l.used.elapsed() < IDLE => {} _ => { *held = None; return; } }
    });
    Ok(synth)
}

/// Makes the sound of these words piece by piece, as 16-bit numbers, until all is said or something newer is.
fn speak(dir: &Path, words: &str, voice: &str, turn: u64, mut give: impl FnMut(Vec<u8>) -> bool) -> Result<(), String> {
    let bad = |e: ptts::Error| format!("The voice stopped: {e}");
    let s = synth(dir)?;
    for sentence in sentences(words) {
        let mut pause = Pause::default();
        for part in s.stream_with(&sentence, &SpeechOptions::default().voice(voice)).map_err(bad)? {
            let part = part.map_err(bad)?;
            if TURN.load(Ordering::Relaxed) != turn { return Ok(()); }
            match pause.after(&part) { Next::Play => {} Next::Skip => continue, Next::End => break }
            if !give(part.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect()) { return Ok(()); }
        }
    }
    Ok(())
}
#[derive(Debug, PartialEq)]
enum Next { Play, Skip, End }
/// How long it has been still since it last spoke. A sentence has no pause over 0.65 s in it (80 measured). A longer one means that the model
/// has missed its end, and seconds of noise may follow: "heats up again. 2. Partial melting." screeched for six.
#[derive(Default)]
struct Pause { spoke: bool, still: usize }
impl Pause {
    fn after(&mut self, part: &[f32]) -> Next {
        if (part.iter().map(|x| x * x).sum::<f32>() / part.len().max(1) as f32).sqrt() >= 0.006 { (self.spoke, self.still) = (true, 0); return Next::Play; }
        self.still += part.len();
        match self.still { n if !self.spoke || n <= 19_200 => Next::Play, n if n <= 28_800 => Next::Skip, _ => Next::End }
    }
}
/// One sentence at a time. The dot of a list number or of a short form ends none.
fn sentences(text: &str) -> Vec<String> {
    const SHORT: [&str; 16] = ["e.g", "i.e", "etc", "st", "dr", "mr", "mrs", "ms", "prof", "vs", "approx", "jr", "sr", "fig", "inc", "u.s"];
    let (mut all, mut now) = (vec![], String::new());
    for w in text.split_whitespace() {
        let number = w.strip_suffix('.').is_some_and(|n| (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
        // "in several stages: 1. Heat": the number belongs to what comes.
        if number && now.ends_with(':') { all.push(std::mem::take(&mut now)); }
        let opens = now.is_empty();
        if !opens { now.push(' '); }
        now += w;
        let bare = w.trim_end_matches(['"', '\'', ')', '\u{201d}', '\u{2019}']);
        let Some(stem) = bare.strip_suffix(['.', '!', '?', '\u{2026}']) else { continue };
        let stem = stem.trim_start_matches(['(', '"', '\u{201c}']).to_lowercase();
        if bare.ends_with('.') && (SHORT.contains(&stem.as_str()) || stem.chars().count() == 1 && stem.chars().all(char::is_alphabetic) || opens && number) { continue; }
        all.push(std::mem::take(&mut now));
    }
    if !now.is_empty() { all.push(now); }
    all
}

#[tauri::command(async)]
pub fn talk_info(app: AppHandle) -> Result<TalkInfo, String> { Ok(info(&dir(&app)?)) }

#[tauri::command(async)]
pub fn talk_get(app: AppHandle, progress: Channel<[u64; 2]>) -> Result<TalkInfo, String> {
    let dir = dir(&app)?;
    fs::create_dir_all(dir.join("voices")).map_err(|e| e.to_string())?;
    for (name, from, there, want) in FILES {
        let file = dir.join(name);
        if file.is_file() { continue; }
        let part = dir.join("part");
        let got = download::<Sha256>(&format!("{from}{there}"), &part, &progress).and_then(|sum| {
            if sum.iter().map(|x| format!("{x:02x}")).collect::<String>() != want { return Err("the download was damaged, so it was thrown away".into()); }
            fs::rename(&part, &file).map_err(|e| e.to_string())
        });
        if got.is_err() { let _ = fs::remove_file(&part); got?; }
    }
    forget();
    Ok(info(&dir))
}

/// Takes the model and its voices off the disk. The user's own stay.
#[tauri::command(async)]
pub fn talk_remove(app: AppHandle) -> Result<TalkInfo, String> {
    let dir = dir(&app)?;
    TURN.fetch_add(1, Ordering::Relaxed);
    forget();
    for (name, ..) in FILES { match fs::remove_file(dir.join(name)) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()), _ => {} } }
    Ok(info(&dir))
}

#[tauri::command(async)]
pub fn talk_add(app: AppHandle, path: PathBuf) -> Result<String, String> {
    const OTHER: &str = "This is no voice for Talk back. It takes voice files of Phonon, which end in .safetensors.";
    if fs::metadata(&path).map_err(|e| e.to_string())?.len() > LARGEST { return Err(OTHER.into()); }
    let b = fs::read(&path).map_err(|e| e.to_string())?;
    if !fits(&b) { return Err(OTHER.into()); }
    let voices = dir(&app)?.join("voices");
    fs::create_dir_all(&voices).map_err(|e| e.to_string())?;
    let name = named(&path, |n| brought(n) || voices.join(format!("{n}.safetensors")).exists());
    fs::write(voices.join(format!("{name}.safetensors")), b).map_err(|e| e.to_string())?;
    forget();
    Ok(name)
}

/// Takes away a voice that the user has added, and no other.
#[tauri::command(async)]
pub fn talk_drop(app: AppHandle, name: String) -> Result<TalkInfo, String> {
    let dir = dir(&app)?;
    if !info(&dir).voices.iter().any(|v| v.own && v.name == name) { return Err("There is no such voice.".into()); }
    fs::remove_file(dir.join("voices").join(format!("{name}.safetensors"))).map_err(|e| e.to_string())?;
    forget();
    Ok(info(&dir))
}

/// Says this, and nothing that was begun before. Ends when all of the sound is made, which is long before it is played.
#[tauri::command(async)]
pub fn talk_say(app: AppHandle, words: String, voice: String, sound: Channel<InvokeResponseBody>) -> Result<(), String> {
    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    speak(&dir(&app)?, &words, &voice, turn, |b| sound.send(InvokeResponseBody::Raw(b)).is_ok())
}
#[tauri::command]
pub fn talk_hush() { TURN.fetch_add(1, Ordering::Relaxed); }
/// Loads the model before the first answer, which would otherwise come more than a second later.
#[tauri::command(async)]
pub fn talk_warm(app: AppHandle, voice: String) -> Result<(), String> {
    let (dir, turn) = (dir(&app)?, TURN.load(Ordering::Relaxed));
    if info(&dir).ready { speak(&dir, "Yes.", &voice, turn, |_| false) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(shape: &str, kind: &str, numbers: usize, x: f32) -> Vec<u8> {
        let head = format!("{{\"speaker_wavs\":{{\"dtype\":\"{kind}\",\"shape\":{shape},\"data_offsets\":[0,{}]}}}}", numbers * 4);
        let mut b = (head.len() as u64).to_le_bytes().to_vec();
        b.extend(head.as_bytes());
        for _ in 0..numbers { b.extend(x.to_le_bytes()); }
        b
    }
    #[test]
    fn a_voice_added_later_does_not_take_the_others_away() {
        let d = std::env::temp_dir().join(format!("tephra-voices-{}", std::process::id()));
        fs::create_dir_all(d.join("voices")).unwrap();
        for f in FILES.iter().filter(|f| !f.0.contains("Edwin")) { fs::write(d.join(f.0), b"x").unwrap(); }
        let i = info(&d);
        let (ready, voices, new) = (i.ready, i.voices.len(), i.new);
        fs::write(d.join("voices/Edwin.safetensors"), b"x").unwrap();
        let all = info(&d);
        fs::remove_file(d.join("model.q8.gguf")).unwrap();
        let none = info(&d);
        fs::remove_dir_all(&d).unwrap();
        assert_eq!((ready, voices, new), (true, 4, vec!["Edwin"]));
        assert!(all.ready && all.new.is_empty() && all.voices.last().is_some_and(|v| v.name == "Edwin" && !v.own));
        assert!(!none.ready && none.new.is_empty());
    }
    #[test]
    fn it_reads_sentence_by_sentence() {
        for (text, all) in [
            ("It heats up again. 2. Partial melting. Most of it melts.", vec!["It heats up again.", "2. Partial melting.", "Most of it melts."]),
            ("It happens in stages: 1. Heat from inside.", vec!["It happens in stages:", "1. Heat from inside."]),
            ("Mount St. Helens, e.g. in 1980, blew up (really!). Gold is at 2,650.40 dollars. J. Smith saw 12. Done", vec!["Mount St. Helens, e.g. in 1980, blew up (really!).", "Gold is at 2,650.40 dollars.", "J. Smith saw 12.", "Done"]),
            ("Yes.", vec!["Yes."]), ("  ", vec![]),
        ] { assert_eq!(sentences(text), all); }
    }
    #[test]
    fn a_long_silence_ends_a_sentence() {
        let (loud, still) = ([0.1f32; 2400], [0.0f32; 2400]);
        let mut p = Pause::default();
        assert!((0..20).all(|_| p.after(&still) == Next::Play), "before the first word");
        assert_eq!(p.after(&loud), Next::Play);
        let went: Vec<Next> = (0..13).map(|_| p.after(&still)).collect();
        assert!(went[..8].iter().all(|n| *n == Next::Play) && went[8..12].iter().all(|n| *n == Next::Skip) && went[12] == Next::End);
        p.after(&loud);
        assert_eq!(p.after(&still), Next::Play);
    }
    #[test]
    fn only_a_voice_is_taken_for_one() {
        assert!(fits(&file("[1,512,125]", "F32", 64_000, 0.5)));
        for b in [file("[1,512,125]", "F32", 63_999, 0.5), file("[1,256,125]", "F32", 32_000, 0.5), file("[1,512,125]", "F16", 64_000, 0.5), file("[1,512,125]", "F32", 64_000, f32::NAN), vec![], b"RIFF1234WAVE".to_vec(), vec![255; 400]] { assert!(!fits(&b)); }
        let mut short = file("[1,512,125]", "F32", 64_000, 0.5);
        short.truncate(5000);
        assert!(!fits(&short));
    }
    #[test]
    fn a_voice_gets_a_name_that_is_free_and_safe() {
        assert_eq!(named(Path::new("C:/x/Grandpa Joe.safetensors"), |_| false), "Grandpa Joe");
        assert_eq!(named(Path::new("C:/x/..&a%b.safetensors"), |_| false), "a b");
        assert_eq!(named(Path::new("C:/x/Imogen.safetensors"), |n| n == "Imogen"), "Imogen 2");
        assert_eq!(named(Path::new("C:/x/%%.safetensors"), |_| false), "My voice");
        assert!(brought("Imogen") && !brought("Imogen 2") && !brought("config"));
    }
    /// With the real files: TALK names their folder.
    #[test]
    #[ignore]
    fn it_speaks_and_stops() {
        let dir = PathBuf::from(std::env::var("TALK").unwrap());
        let i = info(&dir);
        assert_eq!((i.ready, i.voices.iter().filter(|v| !v.own).map(|v| v.name.as_str()).collect::<Vec<_>>()), (true, vec!["Imogen", "Easton", "Zoey", "Toby", "Edwin"]));
        for v in ["Imogen", "Easton", "Zoey", "Toby", "Edwin", "Imogen"] {
            let (t, mut first, mut n) = (Instant::now(), None, 0);
            let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
            speak(&dir, "Done. The sheet is on your desktop as Monthly costs.", v, turn, |b| { first.get_or_insert(t.elapsed()); n += b.len() / 2; true }).unwrap();
            println!("TALK {v}: first sound {:?}, {:.1} s of speech in {:?}", first.unwrap(), n as f32 / 24000.0, t.elapsed());
            assert!(n > 24_000);
        }
        // It took 19 s with six of noise, where others take ten.
        for v in ["Imogen", "Zoey", "Edwin"] {
            let (turn, mut n) = (TURN.fetch_add(1, Ordering::Relaxed) + 1, 0);
            speak(&dir, "Convection currents circulate this material: hot mantle rises, cools as it reaches the top, sinks back down, and heats up again. 2. Partial melting.", v, turn, |b| { n += b.len() / 2; true }).unwrap();
            println!("TALK {v}, the heading: {:.1} s", n as f32 / 24000.0);
            assert!((8.0..13.0).contains(&(n as f32 / 24000.0)));
        }
        let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
        let mut pieces = 0;
        speak(&dir, "This is a long sentence that nobody will hear to its end, as something newer is said in the meantime.", "Zoey", turn, |_| { pieces += 1; talk_hush(); true }).unwrap();
        assert_eq!(pieces, 1, "it stops at once");
    }
}
