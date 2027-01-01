//! Listening for "Tephra": a small speech model on the processor that reads the start of what is said, and which other programs use a
//! microphone, so that a call is left alone. No sound is kept, written to a file or sent.

use crate::{ask::aside, engines::download, voice::voice_dir};
use sha2::Sha256;
use std::{collections::HashMap, fs, path::PathBuf, sync::Mutex};
use tauri::{image::Image, ipc::{Channel, InvokeBody, Request}, AppHandle, Manager};
use transcribe_cpp::{Model, RunOptions, SessionOptions};
use windows::{core::Interface, Win32::{Media::Audio::*, System::Com::{CoCreateInstance, CLSCTX_ALL}}};

/// Moonshine tiny, MIT. It reads only as much sound as there is, while Whisper always works through 30 seconds.
const NAME: &str = "moonshine-tiny-Q8_0.gguf";
const URL: &str = "https://huggingface.co/handy-computer/moonshine-tiny-gguf/resolve/c71a93b8f1cb2b7f7336f31bb54bc96960c16f41/moonshine-tiny-Q8_0.gguf";
const SUM: &str = "2fd348d7b38f97d309cc3ec6848f3f57f537b80244950f07d2637e463f95a3a1";
/// It runs beside everything else for hours, so it gets only a small part of the processor.
const THREADS: i32 = 2;

static LOADED: Mutex<Option<Model>> = Mutex::new(None);

fn file(app: &AppHandle) -> Result<PathBuf, String> { Ok(voice_dir(app)?.join(NAME)) }

#[tauri::command(async)]
pub fn wake_here(app: AppHandle) -> Result<bool, String> { Ok(file(&app)?.is_file()) }

/// Fetches the model once. It takes its real name only after its checksum matches.
#[tauri::command(async)]
pub fn wake_download(app: AppHandle, progress: Channel<[u64; 2]>) -> Result<(), String> {
    let (dir, file) = (voice_dir(&app)?, file(&app)?);
    let part = file.with_extension("part");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let got = download::<Sha256>(URL, &part, &progress).and_then(|sum| {
        let sum: String = sum.iter().map(|x| format!("{x:02x}")).collect();
        if sum != SUM { return Err("the download was damaged, so it was thrown away".into()); }
        fs::rename(&part, &file).map_err(|e| e.to_string())
    });
    if got.is_err() { let _ = fs::remove_file(&part); }
    got
}

#[tauri::command(async)]
pub fn wake_remove(app: AppHandle) -> Result<(), String> {
    wake_release();
    let file = file(&app)?;
    if file.is_file() { fs::remove_file(&file).map_err(|e| e.to_string())?; }
    Ok(())
}

#[tauri::command]
pub fn wake_release() { *LOADED.lock().unwrap_or_else(|e| e.into_inner()) = None; }

fn heard(model: &Model, sound: &[f32]) -> Result<String, String> {
    let options = SessionOptions { n_threads: THREADS, ..Default::default() };
    let said = model.session_with(&options).and_then(|mut s| s.run(sound, &RunOptions::default())).map_err(|e| e.to_string())?;
    Ok(said.text.trim().to_string())
}
/// Talk that is no name can make the small model repeat itself, which it reports as a fault. Then it has not heard the name either.
fn read(model: &Model, sound: &[f32]) -> Result<String, String> {
    heard(model, sound).or_else(|e| if e.contains("repeat") || e.contains("repetition") { Ok(String::new()) } else { Err(e) })
}

/// Takes 16 kHz mono sound as 32-bit floats.
#[tauri::command(async)]
pub fn wake_text(app: AppHandle, request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("the sound did not arrive".into()) };
    let sound: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let model = {
        let mut kept = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        if kept.is_none() { *kept = Some(Model::load(file(&app)?).map_err(|e| e.to_string())?); }
        kept.clone().unwrap()
    };
    read(&model, &sound)
}

/// The processes that are recording from any microphone at this moment.
fn recording() -> Option<Vec<u32>> {
    aside(|| unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let mics = all.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE).ok()?;
        let mut found = Vec::new();
        for i in 0..mics.GetCount().ok()? {
            // A microphone that is unplugged in between is passed over.
            let Ok(sessions) = mics.Item(i).and_then(|m| m.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)).and_then(|m| m.GetSessionEnumerator()) else { continue };
            for n in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions.GetSession(n) else { continue };
                if session.GetState() != Ok(AudioSessionStateActive) { continue }
                if let Ok(id) = session.cast::<IAudioSessionControl2>().and_then(|s| s.GetProcessId()) { if id != 0 && !found.contains(&id) { found.push(id); } }
            }
        }
        Some(found)
    })
}

/// Whether `id` is `top` or was started by it, at any distance. Tephra's own window records in a process of its own.
fn within(id: u32, top: u32, parent: impl Fn(u32) -> Option<u32>) -> bool {
    let mut at = Some(id);
    for _ in 0..16 { match at { Some(p) if p == top => return true, Some(p) => at = parent(p), None => return false } }
    false
}

/// Draws a round red mark with a thin dark rim into the lower right corner of a picture, `size` pixels wide. It is a sign, no button.
fn mark(pixels: &mut [u8], width: u32, height: u32, size: u32) {
    let (r, rim) = (size as f32 / 2.0, size as f32 * 0.12);
    for y in 0..size.min(height) {
        for x in 0..size.min(width) {
            let far = (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r);
            let (solid, red) = ((r - far + 0.5).clamp(0.0, 1.0), (r - rim - far + 0.5).clamp(0.0, 1.0));
            if solid == 0.0 { continue }
            let at = (((height - 1 - y) * width + (width - 1 - x)) * 4) as usize;
            let under = pixels[at + 3] as f32 / 255.0 * (1.0 - solid);
            for (n, full) in [255.0, 48.0, 48.0].into_iter().enumerate() { pixels[at + n] = ((full * red * solid + pixels[at + n] as f32 * under) / (solid + under)) as u8; }
            pixels[at + 3] = ((solid + under) * 255.0) as u8;
        }
    }
}

/// Shows on the button in the taskbar, and on the icon beside the clock if there is one, that Tephra has the microphone open.
fn sign(app: &AppHandle, on: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let badge = on.then(|| { let mut p = vec![0; 32 * 32 * 4]; mark(&mut p, 32, 32, 16); Image::new_owned(p, 32, 32) });
        let _ = window.set_overlay_icon(badge);
    }
    if let (Some(icon), Some(own)) = (app.tray_by_id("main"), app.default_window_icon()) {
        let (mut p, w, h) = (own.rgba().to_vec(), own.width(), own.height());
        if on { mark(&mut p, w, h, w * 3 / 8); }
        let _ = icon.set_icon(Some(Image::new_owned(p, w, h)));
        let _ = icon.set_tooltip(Some(if on { "Tephra: microphone on" } else { "Tephra" }));
    }
}

/// The other programs that are using a microphone. `sign` says whether Tephra's own is open, which is then shown.
#[tauri::command(async)]
pub fn mic_users(app: AppHandle, sign: Option<bool>) -> Vec<String> {
    if let Some(on) = sign { self::sign(&app, on); }
    users()
}

/// Their names. It is asked every two seconds, so what is known of a process is kept while that one records.
fn users() -> Vec<String> {
    static KNOWN: Mutex<Option<HashMap<u32, Option<String>>>> = Mutex::new(None);
    let ids = recording().unwrap_or_default();
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    known.retain(|id, _| ids.contains(id));
    if ids.iter().any(|id| !known.contains_key(id)) {
        let system = sysinfo::System::new_with_specifics(sysinfo::RefreshKind::nothing().with_processes(sysinfo::ProcessRefreshKind::nothing()));
        let of = |id: u32| system.process(sysinfo::Pid::from_u32(id));
        for id in &ids {
            let own = within(*id, std::process::id(), |p| of(p)?.parent().map(|p| p.as_u32()));
            let name = of(*id).map_or("Another program".into(), |p| { let n = p.name().to_string_lossy(); n.strip_suffix(".exe").unwrap_or(&n).to_string() });
            known.insert(*id, (!own).then_some(name));
        }
    }
    let mut names: Vec<String> = known.values().flatten().cloned().collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_window_is_not_another_program() {
        let parent = |id| match id { 30 => Some(20), 20 => Some(10), 7 => Some(8), 8 => Some(7), _ => None };
        assert!(within(30, 10, parent) && within(10, 10, parent));
        assert!(!within(40, 10, parent));
        // Windows gives numbers of processes again, which can make a circle.
        assert!(!within(7, 10, parent));
    }

    #[test]
    fn the_mark_stays_in_its_corner() {
        for (w, h, size) in [(32, 32, 20), (32, 32, 32), (16, 8, 20)] {
            let mut p = vec![0u8; (w * h * 4) as usize];
            mark(&mut p, w, h, size);
            assert!(p.iter().any(|&x| x > 0));
            if size < w { assert!(p[..(w * (h - size) * 4) as usize].iter().all(|&x| x == 0)); }
        }
    }

    #[test]
    fn the_model_is_named_by_its_checksum() {
        assert_eq!(SUM.len(), 64);
        assert!(URL.ends_with(NAME) && !URL.contains("/main/"));
    }

    /// Shows who is using a microphone now. Records nothing itself.
    #[test]
    #[ignore]
    fn who_uses_a_microphone() { println!("USING {:?} | processes {:?}", users(), recording()); }

    /// Reads for the checks in wake-checks, which play recordings: a line "wake|file" or "voice|file" comes in, with raw 32-bit floats in the
    /// file, and "TEXT milliseconds|words" goes out. TEPHRA_VOICE is the folder of the models, TEPHRA_MODEL the name of the large one.
    #[test]
    #[ignore]
    fn reads_for_the_checks() {
        let dir = PathBuf::from(std::env::var("TEPHRA_VOICE").unwrap());
        let (small, large) = (Model::load(dir.join(NAME)).unwrap(), Model::load(dir.join(std::env::var("TEPHRA_MODEL").unwrap())).unwrap());
        println!("READY");
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let Some((kind, file)) = line.trim().split_once('|') else { continue };
            let sound: Vec<f32> = fs::read(file).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            let began = std::time::Instant::now();
            let said = if kind == "wake" { read(&small, &sound).unwrap() } else {
                let options = RunOptions { language: Some("en".into()), ..Default::default() };
                large.session().and_then(|mut s| s.run(&sound, &options)).unwrap().text.trim().to_string()
            };
            println!("TEXT {}|{}", began.elapsed().as_millis(), said.replace('\n', " "));
        }
    }
}
