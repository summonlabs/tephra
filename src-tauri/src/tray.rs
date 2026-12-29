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
    HIDDEN.store(true, Ordering::Relaxed);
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

/// The name this copy holds, as long as it runs.
#[cfg(windows)]
static HELD: std::sync::atomic::AtomicPtr<std::ffi::c_void> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Takes the name that only one Tephra can have. False if another copy was faster; that one comes to the front instead.
/// Windows gives a name to exactly one of several that ask at the same moment, so this holds even while Tephra still loads.
#[cfg(windows)]
pub fn claim(id: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::Security::{InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR};
    use windows_sys::Win32::System::Threading::CreateEventW;
    unsafe {
        // Open to all of this user's programs, as this Tephra may run as administrator and the one that is started does not.
        let mut open: SECURITY_DESCRIPTOR = std::mem::zeroed();
        InitializeSecurityDescriptor(&mut open as *mut _ as _, 1);
        SetSecurityDescriptorDacl(&mut open as *mut _ as _, 1, std::ptr::null(), 0);
        let access = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: &mut open as *mut _ as _, bInheritHandle: 0 };
        let event = CreateEventW(&access, 0, 0, name(id).as_ptr());
        let taken = GetLastError() == ERROR_ALREADY_EXISTS;
        // Without a name Tephra still has to open.
        if event.is_null() { return true; }
        if taken {
            CloseHandle(event);
            return !wake(id);
        }
        HELD.store(event, Ordering::Relaxed);
        true
    }
}
#[cfg(not(windows))]
pub fn claim(_id: &str) -> bool { true }

/// Gives the name back at the very end, so that a Tephra started right after opens and does not call one that is closing.
#[cfg(windows)]
pub fn release() {
    let event = HELD.swap(std::ptr::null_mut(), Ordering::Relaxed);
    if !event.is_null() { unsafe { windows_sys::Win32::Foundation::CloseHandle(event) }; }
}
#[cfg(not(windows))]
pub fn release() {}

/// Starting Tephra again brings this window to the front, hidden or not. A press from while it was still loading counts too.
#[cfg(windows)]
pub fn listen(app: AppHandle) {
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    std::thread::spawn(move || loop {
        let event = HELD.load(Ordering::Relaxed);
        if event.is_null() { return; }
        match unsafe { WaitForSingleObject(event, 400) } {
            WAIT_OBJECT_0 => show(&app),
            WAIT_TIMEOUT => {}
            _ => return,
        }
    });
}
#[cfg(not(windows))]
pub fn listen(_app: AppHandle) {}

/// True if a Tephra is already there. It comes to the front.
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_one_copy_gets_the_name() {
        let id = format!("tephra-test-{}", std::process::id());
        assert!(!wake(&id));
        // Many at the same moment, as from pressing the icon again and again: one opens, the others call it.
        let start = std::sync::Barrier::new(16);
        let opened = std::thread::scope(|s| {
            let all: Vec<_> = (0..16).map(|_| s.spawn(|| { start.wait(); claim(&id) })).collect();
            all.into_iter().map(|t| t.join().unwrap()).filter(|&first| first).count()
        });
        assert_eq!(opened, 1);
        assert!(wake(&id) && !claim(&id));
        // Once it has closed, the next one opens.
        release();
        assert!(!wake(&id) && claim(&id));
        release();
    }
}
