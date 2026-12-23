//! Windows notifications under Tephra's own name and icon, with or without an installer.

use tauri::AppHandle;

#[cfg(windows)]
#[tauri::command(async)]
pub fn notify(app: AppHandle, session: String, title: String, body: String) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    use tauri_winrt_notification::Toast;

    let id = app.config().identifier.clone();
    register(&app, &id)?;
    let handle = app.clone();
    Toast::new(&id)
        .title(&title)
        .text1(&body)
        .on_activated(move |_| {
            if let Some(window) = handle.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            let _ = handle.emit("notification-clicked", &session);
            Ok(())
        })
        .show()
        .map_err(|e| e.to_string())
}

/// Windows takes the name and picture on a notification from this per-user key.
#[cfg(windows)]
fn register(app: &AppHandle, id: &str) -> Result<(), String> {
    use std::sync::OnceLock;
    use tauri::Manager;
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(|| {
        let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let icon = dir.join("tephra.png");
        std::fs::write(&icon, include_bytes!("../icons/128x128.png")).map_err(|e| e.to_string())?;
        let key = windows_registry::CURRENT_USER
            .create(format!(r"Software\Classes\AppUserModelId\{id}"))
            .map_err(|e| e.to_string())?;
        key.set_string("DisplayName", "Tephra").map_err(|e| e.to_string())?;
        key.set_string("IconUri", icon.to_string_lossy().as_ref()).map_err(|e| e.to_string())
    })
    .clone()
}

#[cfg(not(windows))]
#[tauri::command]
pub fn notify(_app: AppHandle, _session: String, _title: String, _body: String) {}
