//! Turns speech into text on this PC, on the processor: Cohere Transcribe 2 as Q5 by default, Nano as a lighter option,
//! or any local GGUF / whisper.cpp .bin ASR model supported by transcribe.cpp.

use crate::engines::download;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Mutex},
    time::{Duration, Instant},
};
use tauri::{ipc::{Channel, InvokeBody, Request}, AppHandle, Manager};
use transcribe_cpp::{Feature, Model, ModelOptions, RunOptions, TranscriptStyle};

struct Builtin { id: &'static str, name: &'static str, label: &'static str, url: &'static str, sum: &'static str, size: u64 }

const FULL: Builtin = Builtin {
    id: "full",
    name: "cohere-transcribe-2.0-Q8_0.gguf",
    label: "Cohere Transcribe 2 (Q8)",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf",
    sum: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
    size: 2_352_361_856,
};
const Q5: Builtin = Builtin {
    id: "q5",
    name: "cohere-transcribe-2.0-Q5_K_M.gguf",
    label: "Cohere Transcribe 2 (Q5)",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q5_K_M.gguf",
    sum: "dc4636fdfaee6f073eedc9f596277571b0d8ae978d5cb350aea1b68f9b1d6c72",
    size: 1_660_023_168,
};
const NANO: Builtin = Builtin {
    id: "nano",
    name: "cohere-transcribe-2.0-nano-Q8_0.gguf",
    label: "Cohere Transcribe 2 Nano",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q8_0.gguf",
    sum: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
    size: 527_797_280,
};
/// The first one is the default. For 6.2 seconds of speech it takes 0.5 seconds, Nano 0.2 and the full one 0.7.
const BUILTINS: [&Builtin; 3] = [&Q5, &NANO, &FULL];

fn builtin(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().copied().find(|b| b.id == id)
}

const CHOICE_FILE: &str = "choice.json";
const IDLE_UNLOAD: Duration = Duration::from_secs(45);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Choice { kind: String, #[serde(default)] path: String }

#[derive(Serialize, Clone, Debug)]
pub struct VoiceInfo {
    active: String,
    custom_path: String,
    custom_label: String,
    installed: Vec<String>,
    ready: bool,
    offer_name: String,
    offer_size: u64,
}

pub fn voice_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("voice"))
}

/// Resolves the active voice model: explicit choice.json first, then any installed built-in (q5 -> nano -> full), else Q5.
fn resolve_choice(dir: &Path) -> Choice {
    if let Ok(raw) = fs::read_to_string(dir.join(CHOICE_FILE)) {
        if let Ok(c) = serde_json::from_str::<Choice>(&raw) {
            if matches!(c.kind.as_str(), "full" | "q5" | "nano" | "custom") { return c; }
        }
    }
    for b in BUILTINS {
        if dir.join(b.name).is_file() { return Choice { kind: b.id.into(), path: String::new() }; }
    }
    Choice { kind: BUILTINS[0].id.into(), path: String::new() }
}

fn save_choice(dir: &Path, c: &Choice) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string(c).map_err(|e| e.to_string())?;
    fs::write(dir.join(CHOICE_FILE), json).map_err(|e| e.to_string())
}

fn active_path(dir: &Path, c: &Choice) -> Option<PathBuf> {
    if c.kind == "custom" {
        (!c.path.trim().is_empty()).then(|| PathBuf::from(&c.path))
    } else {
        Some(dir.join(builtin(&c.kind).unwrap_or(BUILTINS[0]).name))
    }
}

fn info_for(dir: &Path) -> VoiceInfo {
    let c = resolve_choice(dir);
    let mut installed = Vec::new();
    for b in BUILTINS {
        if dir.join(b.name).is_file() { installed.push(b.id.to_string()); }
    }
    let ready = active_path(dir, &c).is_some_and(|p| p.is_file());
    let (offer_name, offer_size) = match builtin(&c.kind) {
        Some(b) => (b.label.to_string(), b.size),
        None => (String::new(), 0),
    };
    let custom_label = if c.kind == "custom" {
        Path::new(&c.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    } else { String::new() };
    VoiceInfo { active: c.kind, custom_path: c.path, custom_label, installed, ready, offer_name, offer_size }
}

/// Validates a custom ASR model using header-only load so invalid files fail immediately without pulling weights into RAM.
fn validate_model(path: &Path) -> Result<String, String> {
    if !path.is_file() { return Err("That model file was not found.".into()); }
    let m = Model::load_with(path, &ModelOptions { metadata_only: true, ..Default::default() })
        .map_err(|_| "That file is not a supported speech-to-text model (GGUF or whisper.cpp .bin).".to_string())?;
    m.capabilities().map_err(|_| "That file is not a speech-to-text (ASR) model.".to_string())?;
    let (arch, variant) = (m.arch(), m.variant());
    Ok(if !variant.is_empty() { format!("{arch} / {variant}") } else if !arch.is_empty() { arch } else {
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    })
}

struct Loaded { path: PathBuf, model: Model, used: Instant }
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);
static REAPING: AtomicBool = AtomicBool::new(false);

fn drop_loaded() {
    *LOADED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn ensure_reaper() {
    if REAPING.swap(true, Ordering::Relaxed) { return; }
    std::thread::spawn(|| {
        loop {
            let wait = {
                let mut guard = LOADED.lock().unwrap_or_else(|e| e.into_inner());
                let Some(entry) = guard.as_ref() else {
                    REAPING.store(false, Ordering::Relaxed);
                    return;
                };
                match IDLE_UNLOAD.checked_sub(entry.used.elapsed()) {
                    Some(left) if !left.is_zero() => left,
                    _ => {
                        *guard = None;
                        REAPING.store(false, Ordering::Relaxed);
                        return;
                    }
                }
            };
            std::thread::sleep(wait.min(Duration::from_secs(5)));
        }
    });
}

/// Keeps the loaded model warm during active dictation/hands-free and drops it after idle timeout or explicit release.
fn cached_model(path: &Path) -> Result<Model, String> {
    {
        let mut guard = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.as_mut().filter(|e| e.path == path) {
            entry.used = Instant::now();
            return Ok(entry.model.clone());
        }
    }
    let model = Model::load(path).map_err(|e| e.to_string())?;
    {
        let mut guard = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(Loaded { path: path.to_path_buf(), model: model.clone(), used: Instant::now() });
    }
    ensure_reaper();
    Ok(model)
}

#[tauri::command(async)]
pub fn voice_ready(app: AppHandle) -> Result<bool, String> {
    Ok(info_for(&voice_dir(&app)?).ready)
}

#[tauri::command(async)]
pub fn voice_info(app: AppHandle) -> Result<VoiceInfo, String> {
    Ok(info_for(&voice_dir(&app)?))
}

#[tauri::command(async)]
pub fn voice_choose(app: AppHandle, kind: String, path: Option<String>) -> Result<VoiceInfo, String> {
    if !matches!(kind.as_str(), "full" | "q5" | "nano" | "custom") { return Err("Unknown voice model.".into()); }
    let chosen_path = if kind == "custom" {
        let p = path.unwrap_or_default().trim().to_string();
        if p.is_empty() { return Err("Choose a speech model file first.".into()); }
        validate_model(Path::new(&p))?;
        p
    } else { String::new() };
    let dir = voice_dir(&app)?;
    save_choice(&dir, &Choice { kind, path: chosen_path })?;
    drop_loaded();
    Ok(info_for(&dir))
}

/// Fetches a built-in voice model once. It takes its real name only after its checksum matches.
#[tauri::command(async)]
pub fn voice_download(app: AppHandle, kind: Option<String>, progress: Channel<[u64; 2]>) -> Result<VoiceInfo, String> {
    let dir = voice_dir(&app)?;
    let id = kind.unwrap_or_else(|| resolve_choice(&dir).kind);
    let b = builtin(&id).unwrap_or(&FULL);
    let file = dir.join(b.name);
    let part = file.with_extension("part");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let got = download::<Sha256>(b.url, &part, &progress).and_then(|sum| {
        let sum: String = sum.iter().map(|x| format!("{x:02x}")).collect();
        if sum != b.sum { return Err("the download was damaged, so it was thrown away".into()); }
        fs::rename(&part, &file).map_err(|e| e.to_string())
    });
    if got.is_err() { let _ = fs::remove_file(&part); got?; }
    save_choice(&dir, &Choice { kind: b.id.into(), path: String::new() })?;
    drop_loaded();
    Ok(info_for(&dir))
}

#[tauri::command(async)]
pub fn voice_remove(app: AppHandle, kind: String) -> Result<VoiceInfo, String> {
    let b = builtin(&kind).ok_or("Unknown voice model.")?;
    let dir = voice_dir(&app)?;
    // Release any active mmap handle before deleting on Windows.
    drop_loaded();
    let file = dir.join(b.name);
    if file.is_file() { fs::remove_file(&file).map_err(|e| e.to_string())?; }
    Ok(info_for(&dir))
}

/// Releases the cached speech model immediately when dictation or hands-free ends.
#[tauri::command]
pub fn voice_release() {
    drop_loaded();
}

/// Takes 16 kHz mono sound as 32-bit floats, and the language of the PC: left to guess, some models hear faint English as another language.
#[tauri::command(async)]
pub fn voice_text(app: AppHandle, request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("the recording did not arrive".into()) };
    write_down(&app, bytes, request.headers().get("language").and_then(|v| v.to_str().ok()).map(String::from))
}

/// The same for sound that came from a phone.
pub fn write_down(app: &AppHandle, bytes: &[u8], language: Option<String>) -> Result<String, String> {
    let sound: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let dir = voice_dir(app)?;
    let c = resolve_choice(&dir);
    let path = active_path(&dir, &c).filter(|p| p.is_file()).ok_or("Voice model is not installed yet.")?;
    let model = cached_model(&path)?;
    let caps = model.capabilities().map_err(|e| e.to_string())?;
    let language = language.filter(|l| caps.languages.len() > 1 && caps.languages.iter().any(|x| x == l));
    let transcript_style = if model.supports(Feature::TranscriptStyle) { TranscriptStyle::Clean } else { TranscriptStyle::Default };
    let options = RunOptions { language, transcript_style, ..Default::default() };
    let said = model.session().and_then(|mut s| s.run(&sound, &options)).map_err(|e| e.to_string())?;
    Ok(said.text.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("tephra-voice-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn default_is_q5_unless_another_is_installed() {
        let d = temp_dir("choice");
        let empty = info_for(&d);
        assert_eq!((empty.active.as_str(), empty.ready, empty.offer_size), ("q5", false, Q5.size));

        // Who has only the full one keeps it, without another download.
        fs::write(d.join(FULL.name), b"").unwrap();
        let full = info_for(&d);
        assert_eq!((full.active.as_str(), full.ready), ("full", true));
        assert_eq!(full.installed, vec!["full".to_string()]);

        fs::write(d.join(NANO.name), b"").unwrap();
        let nano = info_for(&d);
        assert_eq!((nano.active.as_str(), nano.ready), ("nano", true));
        assert_eq!(nano.installed, vec!["nano".to_string(), "full".to_string()]);

        fs::write(d.join(Q5.name), b"").unwrap();
        let q5 = info_for(&d);
        assert_eq!((q5.active.as_str(), q5.ready), ("q5", true));
        assert_eq!(q5.installed, vec!["q5".to_string(), "nano".to_string(), "full".to_string()]);

        fs::remove_file(d.join(FULL.name)).unwrap();
        save_choice(&d, &Choice { kind: "full".into(), path: String::new() }).unwrap();
        let explicit = info_for(&d);
        assert_eq!((explicit.active.as_str(), explicit.ready), ("full", false));

        let _ = fs::remove_dir_all(&d);
    }

    /// Times each installed model: TEPHRA_VOICE is the folder of the models, TEPHRA_SOUND a 16-bit mono WAV of 16,000 samples a second.
    /// What each model writes for the sounds in a folder. For finding out what it makes of a breath or a click.
    #[test]
    #[ignore]
    fn what_is_written_for_each_sound() {
        let (dir, sounds) = (std::env::var("TEPHRA_VOICE").unwrap(), std::env::var("TEPHRA_SOUNDS").unwrap());
        let mut files: Vec<_> = fs::read_dir(sounds).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "wav")).collect();
        files.sort();
        for b in BUILTINS.iter().filter(|b| Path::new(&dir).join(b.name).is_file()) {
            let model = Model::load(Path::new(&dir).join(b.name)).unwrap();
            for f in &files {
                let sound: Vec<f32> = fs::read(f).unwrap()[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
                let options = RunOptions { language: Some("en".into()), ..Default::default() };
                let said = model.session().and_then(|mut s| s.run(&sound, &options)).unwrap();
                println!("SAID {} | {} | {}", b.id, f.file_stem().unwrap().to_string_lossy(), said.text.trim());
            }
        }
    }
    #[test]
    #[ignore]
    fn how_fast_each_model_is() {
        let (Ok(dir), Ok(sound)) = (std::env::var("TEPHRA_VOICE"), std::env::var("TEPHRA_SOUND")) else { return };
        let sound: Vec<f32> = fs::read(sound).unwrap()[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let models: Vec<_> = BUILTINS.iter().filter(|b| Path::new(&dir).join(b.name).is_file()).map(|b| (b.id, Model::load(Path::new(&dir).join(b.name)).unwrap())).collect();
        for round in 0..4 {
            for (id, model) in &models {
                let began = std::time::Instant::now();
                let said = model.session().and_then(|mut s| s.run(&sound, &RunOptions::default())).unwrap();
                println!("{round} {id}: {:.2} s for {:.1} s of speech | {}", began.elapsed().as_secs_f64(), sound.len() as f64 / 16_000.0, said.text.trim());
            }
        }
    }

    #[test]
    fn custom_invalid_file_is_rejected() {
        let d = temp_dir("invalid");
        let bad = d.join("bad.gguf");
        fs::write(&bad, b"not a gguf").unwrap();
        assert!(validate_model(&bad).is_err());
        assert!(validate_model(&d.join("missing.gguf")).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn builtin_catalog_checksums_are_valid() {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for b in BUILTINS {
            assert!(ids.insert(b.id));
            assert!(names.insert(b.name));
            assert_eq!(b.sum.len(), 64);
            assert!(b.sum.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
            assert!(b.size > 0);
        }
    }
}
