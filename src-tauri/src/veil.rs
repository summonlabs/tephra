//! Lets the user minimize the window the model works in without stopping it. A minimized program draws nothing, so once
//! Windows has minimized the window, it is opened again where nobody sees it: fully see-through, behind everything, and with
//! clicks going through it. A click on its button in the taskbar brings it to the front, and it is back at once.
//!
//! How the window was is written into a file before anything is changed. Whoever finds that file without the helper that wrote
//! it puts the window back, so none stays invisible after a crash.
use crate::readout::show;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Windows' own way down to the taskbar takes about this long.
const DOWN: Duration = Duration::from_millis(280);
/// After so long without the model, the window is minimized for real.
const IDLE: Duration = Duration::from_secs(180);
/// A window that comes to the front so soon did so by itself, not because the user clicked it.
const EARLY: Duration = Duration::from_millis(500);

struct Worn { window: usize, process: u32, style: isize, since: Instant, folder: PathBuf }
static WORN: Mutex<Option<Worn>> = Mutex::new(None);
fn worn() -> MutexGuard<'static, Option<Worn>> { WORN.lock().unwrap_or_else(|e| e.into_inner()) }

/// The window the model works in, and when it last did.
pub type Watched = Arc<Mutex<(usize, Option<Instant>)>>;

fn note(folder: &Path) -> PathBuf { folder.with_file_name("hidden.json") }
fn process(window: usize) -> u32 { let mut id = 0; unsafe { GetWindowThreadProcessId(window as _, &mut id) }; id }
fn front() -> usize { unsafe { GetForegroundWindow() as usize } }
fn there(window: usize) -> bool { unsafe { IsWindow(window as _) != 0 } }
fn minimized(window: usize) -> bool { unsafe { IsIconic(window as _) != 0 } }
fn style(window: usize) -> isize { unsafe { GetWindowLongPtrW(window as _, GWL_EXSTYLE) } }
fn dress(window: usize, style: isize) { unsafe { SetWindowLongPtrW(window as _, GWL_EXSTYLE, style); } }
fn solid(window: usize, alpha: u8) -> bool { unsafe { SetLayeredWindowAttributes(window as _, 0, alpha, LWA_ALPHA) != 0 } }
/// Without Windows' own movement when a window opens or closes, which would show for a moment.
fn still(window: usize, on: bool) {
    let on = on as i32;
    unsafe { DwmSetWindowAttribute(window as _, DWMWA_TRANSITIONS_FORCEDISABLED as u32, &on as *const i32 as _, 4); }
}
/// Gives the front back to the window the user had there.
fn give_back(user: usize) {
    if user == 0 || user == front() || !there(user) { return; }
    unsafe {
        // Windows lets only the program with the last input change the window in front. An empty movement is one.
        let nudge = INPUT { r#type: INPUT_MOUSE, Anonymous: std::mem::zeroed() };
        SendInput(1, &nudge, size_of::<INPUT>() as i32);
        SetForegroundWindow(user as _);
    }
}
/// The window that was opened out of the taskbar and has not been told yet that it is in use again.
static ASLEEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// True once for a window that was opened here, before its first shortcut.
pub fn was_asleep(window: usize) -> bool { ASLEEP.compare_exchange(window, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok() }
/// Opens a minimized window without moving to it.
fn open(window: usize) {
    ASLEEP.store(window, Ordering::Relaxed);
    let mut place: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    place.length = size_of::<WINDOWPLACEMENT>() as u32;
    unsafe {
        GetWindowPlacement(window as _, &mut place);
        // One that filled the screen fills it again.
        ShowWindow(window as _, if place.flags & WPF_RESTORETOMAXIMIZED != 0 { SW_RESTORE } else { SW_SHOWNOACTIVATE });
        SetWindowPos(window as _, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Opens a minimized window again where nobody sees it.
pub fn hide(window: usize, folder: &Path) -> Result<(), String> {
    let mut worn = worn();
    if worn.as_ref().is_some_and(|w| w.window == window) {
        if minimized(window) { let user = front(); open(window); give_back(user); }
        return Ok(());
    }
    if let Some(w) = worn.take() { put_away(w); }
    let (user, was) = (front(), style(window));
    let w = Worn { window, process: process(window), style: was, since: Instant::now(), folder: folder.into() };
    let kept = json!({ "window": window, "process": w.process, "style": was, "helper": std::process::id() });
    std::fs::write(note(folder), kept.to_string()).map_err(|e| e.to_string())?;
    // Not WS_EX_NOACTIVATE: that would take its button off the taskbar, and with it the way back.
    dress(window, was | (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize);
    if !solid(window, 0) {
        dress(window, was);
        let _ = std::fs::remove_file(note(folder));
        return Err("Windows does not let Tephra hide that window.".into());
    }
    still(window, true);
    if minimized(window) { open(window); }
    give_back(if user == window { 0 } else { user });
    *worn = Some(w);
    Ok(())
}

fn finish(w: &Worn) {
    dress(w.window, w.style);
    unsafe { SetWindowPos(w.window as _, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED); }
    still(w.window, false);
    let _ = std::fs::remove_file(note(&w.folder));
}
/// Shows it again where it was.
fn show_again(w: Worn) {
    solid(w.window, 255);
    unsafe { DwmFlush(); }
    finish(&w);
}
/// Minimizes it for real, as the user left it.
fn put_away(w: Worn) {
    if there(w.window) {
        solid(w.window, 0);
        unsafe { ShowWindow(w.window as _, SW_SHOWMINNOACTIVE); }
        sleep(Duration::from_millis(50));
        solid(w.window, 255);
    }
    finish(&w);
}

/// The title of the window that is hidden now, for the user to see.
pub fn hidden(folder: &Path) -> Option<String> {
    let kept: Value = serde_json::from_slice(&std::fs::read(note(folder)).ok()?).ok()?;
    let mut name = [0u16; 200];
    let n = unsafe { GetWindowTextW(kept["window"].as_u64()? as usize as _, name.as_mut_ptr(), name.len() as i32) };
    (n > 0).then(|| String::from_utf16_lossy(&name[..n as usize]))
}

/// Puts back a window that a helper left hidden when it was ended by force.
pub fn mend(folder: &Path) {
    let Some(kept) = std::fs::read(note(folder)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    let number = |k: &str| kept[k].as_i64().unwrap_or(0);
    let alive = unsafe {
        let helper = OpenProcess(PROCESS_SYNCHRONIZE, 0, number("helper") as u32);
        let alive = !helper.is_null() && WaitForSingleObject(helper, 0) == 258;
        if !helper.is_null() { CloseHandle(helper); }
        alive
    };
    if alive && number("helper") as u32 != std::process::id() { return; }
    let window = number("window") as usize;
    // Another window may have got the same number since.
    if there(window) && process(window) == number("process") as u32 {
        put_away(Worn { window, process: number("process") as u32, style: number("style") as isize, since: Instant::now(), folder: folder.into() });
    } else { let _ = std::fs::remove_file(note(folder)); }
}

/// Watches the model's window until the helper ends. `may` says whether the user wants this.
pub fn serve(folder: PathBuf, watched: Watched, over: Arc<AtomicBool>, may: impl Fn() -> bool) {
    mend(&folder);
    let mut down: Option<Instant> = None;
    while !over.load(Ordering::Relaxed) {
        let (window, used) = *watched.lock().unwrap_or_else(|e| e.into_inner());
        let idle = used.is_none_or(|at| at.elapsed() > IDLE);
        let mut worn = worn();
        if let Some(w) = worn.as_ref() {
            if !there(w.window) || w.window != window || idle || !may() { if let Some(w) = worn.take() { put_away(w); } }
            else if w.since.elapsed() > EARLY && front() == w.window { if let Some(w) = worn.take() { show_again(w); } }
            down = None;
        } else if window != 0 && !idle && there(window) && minimized(window) && may() {
            let since = *down.get_or_insert_with(Instant::now);
            if since.elapsed() >= DOWN { drop(worn); let _ = hide(window, &folder); down = None; }
        } else { down = None; }
        show::rest(Duration::from_millis(if down.is_some() { 10 } else { 25 }));
    }
    if let Some(w) = worn().take() { put_away(w); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn window() -> usize {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "Static\0".encode_utf16().collect();
            let w = CreateWindowExW(WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), WS_OVERLAPPEDWINDOW, -3000, 100, 400, 300, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            ShowWindow(w, SW_SHOWNOACTIVATE);
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        told.recv().unwrap()
    }
    fn alpha(window: usize) -> u8 { let (mut c, mut a, mut f) = (0, 0, 0); unsafe { GetLayeredWindowAttributes(window as _, &mut c, &mut a, &mut f); } a }

    #[test]
    fn a_minimized_window_goes_on_unseen_and_comes_back() {
        let _turn = crate::windows_of_a_test();
        let folder = std::env::temp_dir().join(format!("tephra-veil-{}", std::process::id())).join("v");
        std::fs::create_dir_all(&folder).unwrap();
        let w = window();
        let (was, user) = (style(w), front());
        let mut place: windows_sys::Win32::Foundation::RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(w as _, &mut place); ShowWindow(w as _, SW_SHOWMINNOACTIVE); }
        assert!(minimized(w));
        hide(w, &folder).unwrap();
        assert!(!minimized(w) && alpha(w) == 0 && style(w) & WS_EX_TRANSPARENT as isize != 0);
        assert!(style(w) & WS_EX_NOACTIVATE as isize == 0, "its button stays in the taskbar");
        assert!(note(&folder).exists() && front() == user, "the user's window stays in front");
        assert!(crate::quiet::picture(w).is_ok(), "it can still be seen by the model");
        show_again(worn().take().unwrap());
        let mut now: windows_sys::Win32::Foundation::RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(w as _, &mut now); }
        assert_eq!((style(w), now.left, now.right, now.bottom), (was, place.left, place.right, place.bottom));
        assert!(!minimized(w) && !note(&folder).exists());
        // Ended by force: another start finds the note. This process wrote it, so it counts as gone.
        hide(w, &folder).unwrap();
        *worn() = None;
        mend(&folder);
        assert!(minimized(w) && style(w) == was && !note(&folder).exists());
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

}
