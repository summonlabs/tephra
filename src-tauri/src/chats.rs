//! Sessions without a folder. Each gets its own in Documents\Tephra, so anything it makes is easy to find.

use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    let path = app.path();
    // The tests keep theirs apart from the user's.
    if app.config().identifier.ends_with(".test") {
        return Ok(path.app_local_data_dir().map_err(|e| e.to_string())?.join("chats"));
    }
    let base = path.document_dir().or_else(|_| path.app_local_data_dir()).map_err(|e| e.to_string())?;
    Ok(base.join("Tephra"))
}

#[tauri::command(async)]
pub fn chats_root(app: AppHandle) -> Result<String, String> {
    Ok(root(&app)?.to_string_lossy().into_owned())
}

#[tauri::command(async)]
pub fn chat_open(app: AppHandle, name: String) -> Result<String, String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return Err("that is not a chat name".into());
    }
    let dir = root(&app)?.join(name);
    fs::create_dir_all(&dir).map_err(|e| format!("could not make a place for this session: {e}"))?;
    Ok(dir.to_string_lossy().into_owned())
}

/// Clears the folder of a deleted session, but only if it is empty: files made there are the user's.
#[tauri::command(async)]
pub fn chat_close(app: AppHandle, path: String) {
    if root(&app).is_ok_and(|r| Path::new(&path).parent() == Some(r.as_path())) {
        let _ = fs::remove_dir(path);
    }
}
