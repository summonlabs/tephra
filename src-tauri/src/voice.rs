//! Turns speech into text on this PC, with Cohere Transcribe 2 Nano running on the processor.

use crate::engines::download;
use sha2::Sha256;
use std::{fs, path::PathBuf};
use tauri::{ipc::{Channel, InvokeBody, Request}, AppHandle, Manager};
use transcribe_cpp::{Model, RunOptions, TranscriptStyle};

const NAME: &str = "cohere-transcribe-2.0-nano-Q8_0.gguf";
const FROM: &str = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/";
const SUM: &str = "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89";

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("voice").join(NAME))
}

#[tauri::command(async)]
pub fn voice_ready(app: AppHandle) -> Result<bool, String> {
    Ok(file(&app)?.is_file())
}

/// Fetches the voice model once. It takes its real name only after its checksum was right.
#[tauri::command(async)]
pub fn voice_download(app: AppHandle, progress: Channel<[u64; 2]>) -> Result<(), String> {
    let file = file(&app)?;
    let part = file.with_extension("part");
    fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    let got = download::<Sha256>(&format!("{FROM}{NAME}"), &part, &progress).and_then(|sum| {
        let sum: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        if sum != SUM { return Err("the download was damaged, so it was thrown away".into()); }
        fs::rename(&part, &file).map_err(|e| e.to_string())
    });
    if got.is_err() { let _ = fs::remove_file(&part); }
    got
}

/// What the model can write.
const LANGUAGES: [&str; 14] = ["en", "fr", "de", "it", "es", "pt", "el", "nl", "pl", "zh", "ja", "ko", "vi", "ar"];

/// Takes 16 kHz mono sound as 32-bit floats, and the language of the PC: left to guess, the model hears faint English as Japanese. The model is let go afterwards, so it holds no memory between uses.
#[tauri::command(async)]
pub fn voice_text(app: AppHandle, request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("the recording did not arrive".into()) };
    write_down(&app, bytes, request.headers().get("language").and_then(|v| v.to_str().ok()).map(String::from))
}

/// The same for sound that came from a phone.
pub fn write_down(app: &AppHandle, bytes: &[u8], language: Option<String>) -> Result<String, String> {
    let sound: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let language = language.filter(|l| LANGUAGES.contains(&l.as_str()));
    let options = RunOptions { language, transcript_style: TranscriptStyle::Clean, ..Default::default() };
    let said = Model::load(file(app)?).and_then(|m| m.session()?.run(&sound, &options)).map_err(|e| e.to_string())?;
    Ok(said.text.trim().to_string())
}
