#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ask;
mod admin;
mod alone;
mod attach;
mod basalt;
mod cell;
mod chats;
mod clip;
mod closeup;
mod codex;
mod computer;
mod context;
mod draw;
mod early;
mod edge;
mod effect;
mod engines;
mod folders;
mod guard;
mod held;
mod hotkey;
mod jobs;
mod lessons;
mod keep;
mod links;
mod logs;
mod pointer;
mod quiet;
mod readout;
mod recorder;
mod relay;
mod remote;
mod rounds;
mod sealed;
mod sound;
mod talk;
mod spots;
mod settle;
#[cfg(feature = "trace")]
mod trace;
mod tray;
mod notify;
mod own;
mod patch;
mod aimed;
mod doubt;
mod veil;
mod windows;
/// Tests that open windows take turns, as one looks at which window lies right behind another. On the desktop that somebody works on they
/// do not run at all: their menus once came up there. Start them on a desktop of their own.
#[cfg(test)]
fn windows_of_a_test() -> std::sync::MutexGuard<'static, ()> {
    assert!(!windows::users_desktop(), "this test opens windows, so it runs only on a desktop of its own");
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}
mod voice;
mod wake;

use tauri::{Manager, RunEvent};

fn main() {
    // Codex starts Tephra a second time, without a window, to use the PC.
    if let (Some("--computer"), Some(folder)) = (std::env::args().nth(1).as_deref(), std::env::args_os().nth(2)) {
        return computer::serve(folder.into());
    }
    // And a third time, to let the model start chats and change settings in the window.
    if let (Some("--own"), Some(folder)) = (std::env::args().nth(1).as_deref(), std::env::args_os().nth(2)) { return own::serve(folder.into()); }
    // It also does so before every command, to ask whether the command may run.
    if std::env::args().nth(1).as_deref() == Some("--guard") { return guard::serve(); }
    let context = tauri::generate_context!();
    let id = context.config().identifier.clone();
    // The live version may run beside the installed one.
    let alone = !cfg!(debug_assertions);
    // A restart by Tephra itself waits for the last copy to be gone. Who runs it is settled before the name is taken.
    admin::wait_for_last();
    if (alone && tray::wake(&id)) || admin::hand_over() || (alone && !tray::claim(&id)) {
        return;
    }
    tauri::Builder::default()
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::closing(window.app_handle()) {
                    api.prevent_close();
                }
            }
        })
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
            if !cfg!(debug_assertions) { attach::clear(app.handle()); }
            tray::listen(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            basalt::basalt_models,
            basalt::basalt_metrics,
            basalt::basalt_slots,
            basalt::basalt_address,
            admin::admin,
            admin::set_admin,
            alone::alone, alone::alone_holds, alone::user_now,
            attach::attach_new, attach::attach_open, attach::attach_part, attach::attach_drop, attach::attach_place,
            talk::talk_info, talk::talk_get, talk::talk_fetch, talk::talk_remove, talk::talk_add, talk::talk_drop, talk::talk_say, talk::talk_hush, talk::talk_warm,
            computer::computer_ready,
            computer::computer_switch,
            computer::computer_spoke,
            computer::computer_hears, computer::computer_said,
            computer::window_names,
            hotkey::hotkey_events,
            hotkey::hotkey_works,
            computer::computer_download,
            computer::computer_step_back,
            computer::computer_pointer,
            computer::computer_hidden,
            context::basalt_contexts,
            context::set_basalt_context,
            chats::chats_root,
            chats::chat_open,
            chats::chat_close,
            folders::folder_look,
            folders::folder_rename,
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
            logs::session_text,
            jobs::job_keep,
            jobs::job_lists,
            keep::undo_list, keep::undo_run, keep::undo_forget, keep::undo_switch,
            links::forget_pages,
            links::explore,
            lessons::lesson_list,
            lessons::lesson_read,
            lessons::lesson_change,
            lessons::lesson_rename,
            lessons::lesson_remove,
            lessons::lesson_restore,
            lessons::lesson_open,
            recorder::watch_events,
            recorder::watch_start,
            recorder::watch_end,
            recorder::watch_keep,
            recorder::watch_drop,
            notify::notify,
            own::own_listen,
            own::own_answer,
            tray::tray,
            readout::readout,
            readout::readout_doing,
            readout::readout_feed,
            readout::readout_screens,
            remote::remote_start,
            remote::remote_stop,
            remote::remote_let_in,
            remote::remote_devices,
            remote::remote_put,
            remote::remote_reply,
            voice::voice_ready,
            voice::voice_info,
            voice::voice_choose,
            voice::voice_download,
            voice::voice_remove,
            voice::voice_release,
            voice::voice_text,
            wake::wake_here,
            wake::wake_download,
            wake::wake_remove,
            wake::wake_text,
            wake::wake_release,
            wake::mic_users
        ])
        .build(context)
        .expect("Tephra could not start")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tray::release();
                let engine = app.state::<codex::Engine>();
                engine.stop("main");
                engine.stop("trial");
            }
        });
}
