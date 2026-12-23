#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod basalt;
mod chats;
mod codex;
mod context;
mod engines;
mod links;
mod logs;
mod relay;
mod notify;
mod voice;

use tauri::{Manager, RunEvent};

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(links::init())
        .manage(codex::Engine::default())
        .setup(|app| {
            // Tells the live version apart from the installed one on the taskbar.
            if cfg!(debug_assertions) {
                if let Some(window) = app.get_webview_window("main") {
                    window.set_title("Tephra Development")?;
                }
            }
            links::allow_microphone(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            basalt::basalt_models,
            basalt::basalt_metrics,
            basalt::basalt_slots,
            basalt::basalt_address,
            context::basalt_context,
            context::set_basalt_context,
            chats::chats_root,
            chats::chat_open,
            chats::chat_close,
            codex::engine_start,
            codex::engine_send,
            engines::engine_info,
            engines::engine_latest,
            engines::engine_download,
            engines::engine_check,
            engines::engine_accept,
            engines::engine_reject,
            engines::engine_go_back,
            engines::trial_open,
            engines::trial_close,
            logs::session_context, logs::session_size,
            logs::session_part,
            logs::all_sessions,
            logs::session_export,
            links::forget_pages,
            notify::notify,
            voice::voice_ready,
            voice::voice_download,
            voice::voice_text
        ])
        .build(tauri::generate_context!())
        .expect("Tephra could not start")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                let engine = app.state::<codex::Engine>();
                engine.stop("main");
                engine.stop("trial");
            }
        });
}
