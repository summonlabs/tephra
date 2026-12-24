//! Closing the window can leave Tephra running beside the clock, so that a phone stays connected and work goes on.
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const ID: &str = "main";
/// Whether closing the window hides it instead.
static KEEP: AtomicBool = AtomicBool::new(false);
static HIDDEN: AtomicBool = AtomicBool::new(false);

/// Turns closing to the tray on or off. Its icon is there as long as it is on.
#[tauri::command]
pub fn tray(app: AppHandle, on: bool) -> Result<(), String> {
    KEEP.store(on, Ordering::Relaxed);
    if !on {
        app.remove_tray_by_id(ID);
        // Without the icon there would be no way back to a hidden window.
        if HIDDEN.load(Ordering::Relaxed) {
            show(&app);
        }
        return Ok(());
    }
    if app.tray_by_id(ID).is_some() {
        return Ok(());
    }
    let build = || -> tauri::Result<()> {
        let open = MenuItem::with_id(&app, "open", "Open Tephra", true, None::<&str>)?;
        let quit = MenuItem::with_id(&app, "quit", "Quit Tephra", true, None::<&str>)?;
        let mut icon = TrayIconBuilder::with_id(ID)
            .tooltip("Tephra")
            .menu(&Menu::with_items(&app, &[&open, &quit])?)
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| match event.id().as_ref() {
                "open" => show(app),
                "quit" => app.exit(0),
                _ => {}
            })
            .on_tray_icon_event(|icon, event| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                    show(icon.app_handle());
                }
            });
        if let Some(picture) = app.default_window_icon() {
            icon = icon.icon(picture.clone());
        }
        icon.build(&app).map(drop)
    };
    build().map_err(|e| {
        KEEP.store(false, Ordering::Relaxed);
        format!("Windows did not take the icon: {e}")
    })
}

/// Called when the window is about to close. True if it was hidden instead.
pub fn closing(app: &AppHandle) -> bool {
    if !KEEP.load(Ordering::Relaxed) {
        return false;
    }
    let Some(window) = app.get_webview_window("main") else { return false };
    if window.hide().is_err() {
        return false;
    }
    if !HIDDEN.swap(true, Ordering::Relaxed) {
        listen(app.clone());
    }
    true
}

/// Brings the window back, from wherever it is.
pub fn show(app: &AppHandle) {
    HIDDEN.store(false, Ordering::Relaxed);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg(windows)]
fn name(id: &str) -> Vec<u16> {
    format!("Local\\{id}.show").encode_utf16().chain([0]).collect()
}

/// While the window is hidden, starting Tephra again brings it back instead of opening a second one.
#[cfg(windows)]
fn listen(app: AppHandle) {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::Security::{InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR};
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    std::thread::spawn(move || unsafe {
        // Open to all of this user's programs, as this Tephra may run as administrator and the one that is started does not.
        let mut open: SECURITY_DESCRIPTOR = std::mem::zeroed();
        InitializeSecurityDescriptor(&mut open as *mut _ as _, 1);
        SetSecurityDescriptorDacl(&mut open as *mut _ as _, 1, std::ptr::null(), 0);
        let access = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: &mut open as *mut _ as _, bInheritHandle: 0 };
        let event = CreateEventW(&access, 0, 0, name(&app.config().identifier).as_ptr());
        if event.is_null() {
            return;
        }
        while HIDDEN.load(Ordering::Relaxed) {
            if WaitForSingleObject(event, 400) == WAIT_OBJECT_0 {
                show(&app);
            }
        }
        CloseHandle(event);
    });
}
#[cfg(not(windows))]
fn listen(_app: AppHandle) {}

/// Called before anything else. True if a hidden Tephra was there and has come back.
#[cfg(windows)]
pub fn wake(id: &str) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name(id).as_ptr());
        if event.is_null() {
            return false;
        }
        // Only the program the user has just started may put a window in front, so it passes that on.
        AllowSetForegroundWindow(ASFW_ANY);
        let told = SetEvent(event) != 0;
        CloseHandle(event);
        told
    }
}
#[cfg(not(windows))]
pub fn wake(_id: &str) -> bool {
    false
}
