//! Reads answers aloud with a voice of its own, on the processor of this PC: Phonon (gradium-ai/xn-ptts), English. The window plays the sound.
//! A voice is one small file. The first five of voices.json come with the model, the others when the user presses them, and the user may add
//! files of their own.

use crate::{engines::download, voice::voice_dir};
use ptts::{checkpoint::{Checkpoint, ResolveOptions}, preprocess::Lang, synth::{DeviceKind, Quant, SpeechOptions, Synth}};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex, Once, OnceLock}, time::{Duration, Instant, SystemTime}};
use tauri::{ipc::{Channel, InvokeResponseBody}, AppHandle};

const MODEL: &str = "https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/";
const VOICES: &str = "https://huggingface.co/gradium/phonon-voices/resolve/6eb682034a8b7ddf8b0cc14664975b93f1bcb403/voices/";
/// The model: the name here and there, and the checksum. The large one is last, so that little is lost if the connection breaks early.
const FILES: [(&str, &str); 3] = [
    ("config.json", "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85"),
    ("tokenizer.json", "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936"),
    ("model.q8.gguf", "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae"),
];
/// A voice that Tephra knows. voices.json is the only list of them, in the order in which they are shown. The page gets it from here.
#[derive(serde::Deserialize)]
struct Known { name: String, file: String, sha256: String, who: String }
/// So many of them are recommended, and come with the model.
const FIRST: usize = 5;
fn known() -> &'static [Known] {
    static ALL: OnceLock<Vec<Known>> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("voices.json")).expect("voices.json"))
}
/// The model and its voices are forgotten after so long without a word.
const IDLE: Duration = Duration::from_secs(300);
/// A voice file is 250 KB. Anything much larger is something else.
const LARGEST: u64 = 2_000_000;

/// A voice that is on this PC, by the name of its file.
#[derive(Serialize)]
pub struct Talker { name: String, own: bool }
/// One of voices.json, and the name of its file if it is here.
#[derive(Serialize)]
pub struct Listed { name: &'static str, who: &'static str, first: bool, voice: Option<String> }
#[derive(Serialize)]
pub struct TalkInfo { ready: bool, voices: Vec<Talker>, list: Vec<Listed> }

struct Loaded { synth: Arc<Synth>, used: Instant }
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);
/// The number of the last thing to say. An older one stops when it sees another.
static TURN: AtomicU64 = AtomicU64::new(0);

fn dir(app: &AppHandle) -> Result<PathBuf, String> { Ok(voice_dir(app)?.join("talk")) }

/// The checksum of a file, which is worked out again only when the file is another one.
fn sum(path: &Path) -> Option<String> {
    static KNOWN: Mutex<Option<HashMap<PathBuf, (u64, SystemTime, String)>>> = Mutex::new(None);
    let about = fs::metadata(path).ok().filter(|m| m.len() <= LARGEST)?;
    let (long, at) = (about.len(), about.modified().ok()?);
    let mut all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    if let Some((_, _, sum)) = all.get(path).filter(|k| (k.0, k.1) == (long, at)) { return Some(sum.clone()); }
    let sum = hex(&Sha256::digest(fs::read(path).ok()?));
    all.insert(path.into(), (long, at, sum.clone()));
    Some(sum)
}
fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

/// Which file each of these voices is, and the files that are the user's own. The name alone does not tell: the user may have added a Freya
/// before Tephra had one. So a voice is what it is by its checksum, and where its name is taken its file is called "Freya 2".
fn sorted(dir: &Path, list: &[Known]) -> (Vec<Option<String>>, Vec<String>) {
    let (mut here, mut own) = (vec![None; list.len()], vec![]);
    for path in fs::read_dir(dir.join("voices")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "safetensors")) {
        let Some(name) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        let called = |k: &Known| name.strip_prefix(&k.name).is_some_and(|rest| rest.is_empty() || rest.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok()));
        match list.iter().position(|k| called(k) && sum(&path).is_some_and(|s| s == k.sha256)) { Some(n) if here[n].is_none() => here[n] = Some(name), _ => own.push(name) }
    }
    own.sort_by_key(|n| n.to_lowercase());
    (here, own)
}
fn info(dir: &Path, list: &'static [Known]) -> TalkInfo {
    let (here, own) = sorted(dir, list);
    // Who fetched them before others were added here goes on with the ones they have.
    let voices: Vec<Talker> = here.iter().flatten().map(|n| Talker { name: n.clone(), own: false }).chain(own.into_iter().map(|name| Talker { name, own: true })).collect();
    let ready = !voices.is_empty() && FILES.iter().all(|f| dir.join(f.0).is_file());
    TalkInfo { ready, voices, list: list.iter().zip(here).enumerate().map(|(n, (k, voice))| Listed { name: &k.name, who: &k.who, first: n < FIRST, voice }).collect() }
}

/// Fetches a file under a name that nobody else uses, and lets it stand only if it is the right one.
fn bring(dir: &Path, url: &str, want: &str, progress: &Channel<[u64; 2]>) -> Result<PathBuf, String> {
    static PARTS: AtomicU64 = AtomicU64::new(0);
    let part = dir.join(format!("part-{}", PARTS.fetch_add(1, Ordering::Relaxed)));
    let got = download::<Sha256>(url, &part, progress).and_then(|sum| if hex(&sum) == want { Ok(()) } else { Err("the download was damaged, so it was thrown away".into()) });
    if got.is_err() { let _ = fs::remove_file(&part); }
    got.map(|_| part)
}
/// Fetches one voice, if it is not here, and tells the name of its file. Two at once do not get in each other's way.
fn bring_voice(dir: &Path, from: &str, list: &[Known], n: usize, progress: &Channel<[u64; 2]>) -> Result<String, String> {
    static STORE: Mutex<()> = Mutex::new(());
    let here = || sorted(dir, list).0[n].clone();
    if let Some(name) = here() { return Ok(name); }
    let voices = dir.join("voices");
    fs::create_dir_all(&voices).map_err(|e| e.to_string())?;
    let part = bring(dir, &format!("{from}{}", list[n].file), &list[n].sha256, progress)?;
    let _one = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(name) = here() { let _ = fs::remove_file(part); return Ok(name); }
    let file = |name: &str| voices.join(format!("{name}.safetensors"));
    let name = free(&list[n].name, |n| file(n).exists());
    fs::rename(&part, file(&name)).map_err(|e| { let _ = fs::remove_file(&part); e.to_string() })?;
    Ok(name)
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
    free(&first, taken)
}
fn free(first: &str, taken: impl Fn(&str) -> bool) -> String { (1..).map(|n| if n == 1 { first.to_string() } else { format!("{first} {n}") }).find(|n| !taken(n)).unwrap_or_default() }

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
    for v in info(dir, known()).voices { if let Err(e) = synth.add_voice_file(&v.name, &dir.join("voices").join(format!("{}.safetensors", v.name))) { eprintln!("voice {}: {e}", v.name); } }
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
pub fn talk_info(app: AppHandle) -> Result<TalkInfo, String> {
    static SWEPT: Once = Once::new();
    let dir = dir(&app)?;
    // What was half fetched when Tephra was closed. The page asks for this first, so nothing is on its way yet.
    SWEPT.call_once(|| for e in fs::read_dir(&dir).into_iter().flatten().flatten() { if e.file_name().to_string_lossy().starts_with("part") { let _ = fs::remove_file(e.path()); } });
    Ok(info(&dir, known()))
}

/// The model with the recommended voices, which is needed once.
#[tauri::command(async)]
pub fn talk_get(app: AppHandle, progress: Channel<[u64; 2]>) -> Result<TalkInfo, String> {
    let dir = dir(&app)?;
    fs::create_dir_all(dir.join("voices")).map_err(|e| e.to_string())?;
    for n in 0..FIRST { bring_voice(&dir, VOICES, known(), n, &progress)?; }
    for (name, want) in FILES {
        let file = dir.join(name);
        if !file.is_file() { fs::rename(bring(&dir, &format!("{MODEL}{name}"), want, &progress)?, &file).map_err(|e| e.to_string())?; }
    }
    forget();
    Ok(info(&dir, known()))
}

/// One voice of the list, for listening to it or choosing it. Tells the name of its file, and how things stand now.
#[tauri::command(async)]
pub fn talk_fetch(app: AppHandle, name: String) -> Result<(String, TalkInfo), String> {
    let dir = dir(&app)?;
    let n = known().iter().position(|k| k.name == name).ok_or("There is no such voice.")?;
    let voice = bring_voice(&dir, VOICES, known(), n, &Channel::new(|_| Ok(())))?;
    // The model that is loaded learns it, as loading it again would take a second. While it speaks it cannot, and is loaded again then.
    let mut held = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let learnt = held.as_mut().is_none_or(|l| Arc::get_mut(&mut l.synth).is_some_and(|s| s.add_voice_file(&voice, &dir.join("voices").join(format!("{voice}.safetensors"))).is_ok()));
    if !learnt { *held = None; }
    drop(held);
    Ok((voice, info(&dir, known())))
}

/// Takes the model and all voices that were fetched off the disk. The user's own stay.
#[tauri::command(async)]
pub fn talk_remove(app: AppHandle) -> Result<TalkInfo, String> {
    let dir = dir(&app)?;
    TURN.fetch_add(1, Ordering::Relaxed);
    forget();
    let voices = sorted(&dir, known()).0.into_iter().flatten().map(|n| format!("voices/{n}.safetensors"));
    for name in voices.chain(FILES.iter().map(|f| f.0.to_string())) { match fs::remove_file(dir.join(name)) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()), _ => {} } }
    Ok(info(&dir, known()))
}

#[tauri::command(async)]
pub fn talk_add(app: AppHandle, path: PathBuf) -> Result<String, String> {
    const OTHER: &str = "This is no voice for Talk back. It takes voice files of Phonon, which end in .safetensors.";
    if fs::metadata(&path).map_err(|e| e.to_string())?.len() > LARGEST { return Err(OTHER.into()); }
    let b = fs::read(&path).map_err(|e| e.to_string())?;
    if !fits(&b) { return Err(OTHER.into()); }
    let voices = dir(&app)?.join("voices");
    fs::create_dir_all(&voices).map_err(|e| e.to_string())?;
    let name = named(&path, |n| known().iter().any(|k| k.name.eq_ignore_ascii_case(n)) || voices.join(format!("{n}.safetensors")).exists());
    fs::write(voices.join(format!("{name}.safetensors")), b).map_err(|e| e.to_string())?;
    forget();
    Ok(name)
}

/// Takes away a voice that the user has added, and no other.
#[tauri::command(async)]
pub fn talk_drop(app: AppHandle, name: String) -> Result<TalkInfo, String> {
    let dir = dir(&app)?;
    if !sorted(&dir, known()).1.contains(&name) { return Err("There is no such voice.".into()); }
    fs::remove_file(dir.join("voices").join(format!("{name}.safetensors"))).map_err(|e| e.to_string())?;
    forget();
    Ok(info(&dir, known()))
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
    if info(&dir, known()).ready { speak(&dir, "Yes.", &voice, turn, |_| false) } else { Ok(()) }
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
    /// A folder of its own, and a list of six made-up voices whose files say their name.
    fn made_up(what: &str) -> (PathBuf, &'static [Known]) {
        let d = std::env::temp_dir().join(format!("tephra-voices-{what}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("voices")).unwrap();
        for f in FILES { fs::write(d.join(f.0), b"x").unwrap(); }
        let list = ["Ann", "Ben", "Cleo", "Dan", "Eve", "Freya"].map(|n| Known { name: n.into(), file: format!("{n}.bin"), sha256: hex(&Sha256::digest(n)), who: "British woman".into() });
        (d, Vec::from(list).leak())
    }
    fn files(d: &Path) -> Vec<String> {
        let mut all: Vec<String> = [d.to_path_buf(), d.join("voices")].iter().flat_map(|d| fs::read_dir(d).unwrap().flatten()).filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !FILES.iter().any(|f| f.0 == n)).collect();
        all.sort();
        all
    }
    #[test]
    fn the_list_has_25_voices_and_each_only_once() {
        let all = known();
        assert_eq!(all.len(), 25);
        for (n, k) in all.iter().enumerate() {
            assert!(k.sha256.len() == 64 && k.file.ends_with(".safetensors") && k.who.contains(' '), "{}", k.name);
            assert!(all[..n].iter().all(|o| o.name != k.name && o.file != k.file && o.sha256 != k.sha256), "{}", k.name);
        }
    }
    #[test]
    fn a_voice_added_later_does_not_take_the_others_away() {
        let (d, list) = made_up("later");
        for k in &list[..4] { fs::write(d.join(format!("voices/{}.safetensors", k.name)), &k.name).unwrap(); }
        let i = info(&d, list);
        fs::remove_file(d.join("model.q8.gguf")).unwrap();
        let none = info(&d, list);
        fs::remove_dir_all(&d).unwrap();
        assert!(i.ready && i.voices.len() == 4 && i.voices.iter().all(|v| !v.own));
        assert_eq!(i.list.iter().map(|l| (l.voice.is_some(), l.first)).collect::<Vec<_>>(), [(true, true), (true, true), (true, true), (true, true), (false, true), (false, false)]);
        assert!(!none.ready && none.voices.len() == 4);
    }
    #[test]
    fn a_file_of_the_user_that_is_called_like_a_voice_of_the_list_stays_theirs() {
        let (d, list) = made_up("same-name");
        fs::write(d.join("voices/Freya.safetensors"), b"my own Freya").unwrap();
        let from = serve(vec![("/Freya.bin", b"Freya".to_vec(), 5)]);
        let before = sorted(&d, list);
        let name = bring_voice(&d, &from, list, 5, &Channel::new(|_| Ok(()))).unwrap();
        let (here, own) = sorted(&d, list);
        let mine = fs::read(d.join("voices/Freya.safetensors")).unwrap();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!((before.0[5].clone(), before.1), (None, vec!["Freya".to_string()]));
        assert_eq!((name.as_str(), here[5].as_deref(), own, mine.as_slice()), ("Freya 2", Some("Freya 2"), vec!["Freya".to_string()], b"my own Freya".as_slice()));
    }
    /// Answers each address once or more, with so many bytes announced. Any other is "not found".
    fn serve(pages: Vec<(&'static str, Vec<u8>, usize)>) -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/", l.local_addr().unwrap());
        std::thread::spawn(move || for s in l.incoming().flatten() {
            let (mut s, mut b) = (s, [0u8; 2048]);
            let n = s.read(&mut b).unwrap_or(0);
            let asked = String::from_utf8_lossy(&b[..n]).split(' ').nth(1).unwrap_or("").to_string();
            let _ = match pages.iter().find(|p| p.0 == asked) {
                Some((_, body, long)) => s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {long}\r\nconnection: close\r\n\r\n").as_bytes()).and_then(|_| s.write_all(body)),
                None => s.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"),
            };
        });
        at
    }
    #[test]
    fn a_voice_is_fetched_whole_or_not_at_all() {
        let (d, list) = made_up("fetch");
        let none = Channel::new(|_| Ok(()));
        let good = serve(vec![("/Ann.bin", b"Ann".to_vec(), 3), ("/Ben.bin", b"Bad".to_vec(), 3), ("/Cleo.bin", b"Cl".to_vec(), 4)]);
        let damaged = bring_voice(&d, &good, list, 1, &none).unwrap_err();
        let broken = bring_voice(&d, &good, list, 2, &none).unwrap_err();
        let missing = bring_voice(&d, &good, list, 3, &none).unwrap_err();
        // Nobody answers there.
        let closed = "http://127.0.0.1:1/".to_string();
        let nobody = bring_voice(&d, &closed, list, 0, &none).unwrap_err();
        let left = files(&d);
        // The same once more, twice at the same time, and then without asking anybody.
        let both: Vec<_> = std::thread::scope(|s| [0, 1].map(|_| s.spawn(|| bring_voice(&d, &good, list, 0, &Channel::new(|_| Ok(()))))).map(|t| t.join().unwrap()).into());
        let again = bring_voice(&d, &closed, list, 0, &none);
        let now = files(&d);
        fs::remove_dir_all(&d).unwrap();
        assert!(damaged.contains("damaged") && broken.contains("stopped") && missing.contains("404") && nobody.contains("failed"), "{damaged} | {broken} | {missing} | {nobody}");
        assert!(left.is_empty(), "{left:?}");
        assert_eq!((both, again), (vec![Ok("Ann".to_string()), Ok("Ann".to_string())], Ok("Ann".to_string())));
        assert_eq!(now, ["Ann.safetensors"]);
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
        assert!(known().iter().any(|k| k.name == "Imogen") && !known().iter().any(|k| k.name == "Imogen 2"));
    }
    /// With the real files and the internet: TALK names a folder with the model, which gets all voices. HALF is 0 or 1.
    #[test]
    #[ignore]
    fn every_voice_of_the_list_is_fetched_and_speaks() {
        let (dir, half) = (PathBuf::from(std::env::var("TALK").unwrap()), std::env::var("HALF").unwrap().parse::<usize>().unwrap());
        let mut wrong = vec![];
        for (n, k) in known().iter().enumerate().filter(|(n, _)| n % 2 == half) {
            let t = Instant::now();
            let name = match bring_voice(&dir, VOICES, known(), n, &Channel::new(|_| Ok(()))) { Ok(name) => name, Err(e) => { wrong.push(format!("{}: {e}", k.name)); continue; } };
            let fetched = t.elapsed();
            forget();
            let (turn, mut long, mut loud) = (TURN.fetch_add(1, Ordering::Relaxed) + 1, 0, 0i16);
            let said = speak(&dir, "Hot mantle rises, cools as it reaches the top, sinks back down, and heats up again. 2. Partial melting.", &name, turn, |b| { long += b.len() / 2; loud = b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]).saturating_abs()).max().unwrap_or(0).max(loud); true });
            let secs = long as f32 / 24000.0;
            println!("VOICE {name}: fetched in {fetched:.1?}, {secs:.1} s, loudest {loud}");
            if said.is_err() || !(5.5..12.0).contains(&secs) || loud < 3000 { wrong.push(format!("{name}: {said:?} {secs:.1} s, loudest {loud}")); }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
    /// With the real files: TALK names their folder.
    #[test]
    #[ignore]
    fn it_speaks_and_stops() {
        let dir = PathBuf::from(std::env::var("TALK").unwrap());
        let i = info(&dir, known());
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
