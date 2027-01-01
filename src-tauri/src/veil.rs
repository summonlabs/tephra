//! Lets the user minimize the window the model works in without stopping it. A minimized program draws nothing, so once
//! Windows has minimized the window, it is opened again where nobody sees it: fully see-through, behind everything, and with
//! clicks going through it. A click on its button in the taskbar brings it to the front, and it is back at once.
//!
//! How the window was is written into a file before anything is changed. Whoever finds that file without the helper that wrote
//! it puts the window back, so none stays invisible after a crash.
//!
//! What opens over that window, such as "Save as", is a window of its own. It is made see-through the moment it is made, before its
//! program shows it. How it was is kept with the window itself, as a file would take too long.
use crate::readout::show;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Arc, Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows_sys::Win32::System::Threading::{GetCurrentThreadId, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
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
/// The window that is hidden now, for the thread that hears of new ones.
static HOST: AtomicUsize = AtomicUsize::new(0);
/// What was hidden over it, and when it was made or shown last.
static OVER: Mutex<Vec<(usize, Instant)>> = Mutex::new(Vec::new());
fn over_it() -> MutexGuard<'static, Vec<(usize, Instant)>> { OVER.lock().unwrap_or_else(|e| e.into_inner()) }
fn every(mut each: impl FnMut(usize)) {
    unsafe extern "system" fn note(window: HWND, list: LPARAM) -> i32 { unsafe { (*(list as *mut Vec<usize>)).push(window as usize); } 1 }
    let mut all: Vec<usize> = vec![];
    unsafe { EnumWindows(Some(note), &mut all as *mut _ as LPARAM); }
    for w in all { each(w); }
}
fn above(window: usize) -> usize { unsafe { GetWindow(window as _, GW_OWNER) as usize } }
fn thread(window: usize) -> u32 { unsafe { GetWindowThreadProcessId(window as _, std::ptr::null_mut()) } }
fn visible(window: usize) -> bool { unsafe { IsWindowVisible(window as _) != 0 } }
/// Whether a window belongs to the hidden one. Office gives some of its dialogs to a window that is never seen. Those count only while the
/// program has no other window open, as they could be the user's there.
fn hers(window: usize, host: usize) -> bool {
    let mut w = above(window);
    if w == 0 || ["IME", "MSCTFIME UI"].contains(&crate::quiet::class(window).as_str()) { return false; }
    let mut unseen = true;
    for _ in 0..6 { if w == host { return true; } if w == 0 { break; } unseen &= !visible(w); w = above(w); }
    if !unseen || thread(window) != thread(host) { return false; }
    let mut alone = true;
    every(|w| alone &= w == host || thread(w) != thread(host) || above(w) != 0 || !visible(w) || minimized(w) || unsafe { GetWindowTextLengthW(w as _) } == 0);
    alone
}
/// Stands on a window that was hidden over another: the helper that did it, and how the window was.
fn mark() -> Vec<u16> { "TephraHidThis\0".encode_utf16().collect() }
fn marked(window: usize) -> Option<(u32, isize)> {
    let m = unsafe { GetPropW(window as _, mark().as_ptr()) } as usize;
    (m != 0).then_some(((m >> 32) as u32, m as u32 as i32 as isize))
}
fn clear(window: usize) -> bool { let mut a = 255; unsafe { GetLayeredWindowAttributes(window as _, std::ptr::null_mut(), &mut a, std::ptr::null_mut()) != 0 && a == 0 } }
/// Hides a window that belongs to the hidden one. Clicks go through what is fully see-through, without WS_EX_TRANSPARENT: with that one
/// Tephra would take a dialog of Office for a shadow.
fn cover(window: usize) {
    if marked(window).is_none() {
        // A program that does not answer would keep this one waiting as well.
        if unsafe { IsHungAppWindow(window as _) } != 0 { return; }
        let was = style(window);
        let m = (std::process::id() as usize) << 32 | was as u32 as usize;
        if unsafe { SetPropW(window as _, mark().as_ptr(), m as _) } == 0 { return; }
        dress(window, was | WS_EX_LAYERED as isize);
    }
    if !solid(window, 0) { uncover(window); return; }
    let mut over = over_it();
    over.retain(|o| o.0 != window && there(o.0));
    over.push((window, Instant::now()));
}
fn uncover(window: usize) {
    let Some((_, was)) = marked(window) else { return };
    unsafe { RemovePropW(window as _, mark().as_ptr()); }
    let layers = was & WS_EX_LAYERED as isize != 0;
    // One that was see-through in parts draws itself anew, such as a shadow.
    if layers { dress(window, was & !(WS_EX_LAYERED as isize)); dress(window, was); }
    let framed = unsafe { GetWindowLongPtrW(window as _, GWL_STYLE) } as u32 & WS_CAPTION == WS_CAPTION;
    if !layers || framed { solid(window, 255); }
    if !layers { dress(window, was); }
}
/// Brings back all that was hidden over a window by this helper, or by one that is gone.
fn uncover_all() { every(|w| if marked(w).is_some_and(|(helper, _)| !works(helper)) { uncover(w); }); over_it().clear(); }
/// Whether another helper is there.
fn works(helper: u32) -> bool {
    if helper == std::process::id() { return false; }
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, helper);
        let alive = !h.is_null() && WaitForSingleObject(h, 0) == 258;
        if !h.is_null() { CloseHandle(h); }
        alive
    }
}
#[link(name = "user32")]
extern "system" {
    fn SetWinEventHook(first: u32, last: u32, module: isize, call: unsafe extern "system" fn(isize, u32, HWND, i32, i32, u32, u32), process: u32, thread: u32, flags: u32) -> isize;
    fn UnhookWinEvent(hook: isize) -> i32;
}
/// Windows tells of each window as it is made and as it shows. A program takes longer to show a dialog than this needs to hide it.
unsafe extern "system" fn came(_: isize, event: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    const GONE: u32 = 0x8001;
    let (host, window) = (HOST.load(Ordering::Relaxed), window as usize);
    if host != 0 && window != 0 && object == 0 && child == 0 && event != GONE && hers(window, host) { cover(window); }
}
/// Hears of new windows until it is told to end. It does nothing else, as waiting with a time limit hears of them too late.
fn listen(tell: std::sync::mpsc::Sender<u32>) {
    unsafe {
        let mut m = std::mem::zeroed();
        // Makes the queue, so that the word to end cannot come too early.
        PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        let hook = SetWinEventHook(0x8000, 0x8002, 0, came, 0, 0, 0);
        let _ = tell.send(GetCurrentThreadId());
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        if hook != 0 { UnhookWinEvent(hook); }
    }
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
static ASLEEP: AtomicUsize = AtomicUsize::new(0);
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
    // A dialog that was open shows again together with its window.
    HOST.store(window, Ordering::Relaxed);
    every(|o| if hers(o, window) { cover(o); });
    if minimized(window) { open(window); }
    give_back(if user == window { 0 } else { user });
    *worn = Some(w);
    Ok(())
}

fn finish(w: &Worn) {
    HOST.store(0, Ordering::Relaxed);
    uncover_all();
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
    let Some(kept) = std::fs::read(note(folder)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return uncover_all() };
    let number = |k: &str| kept[k].as_i64().unwrap_or(0);
    if works(number("helper") as u32) { return; }
    let window = number("window") as usize;
    // Another window may have got the same number since.
    if there(window) && process(window) == number("process") as u32 {
        put_away(Worn { window, process: number("process") as u32, style: number("style") as isize, since: Instant::now(), folder: folder.into() });
    } else { let _ = std::fs::remove_file(note(folder)); uncover_all(); }
}

/// Watches the model's window until the helper ends. `may` says whether the user wants this.
pub fn serve(folder: PathBuf, watched: Watched, over: Arc<AtomicBool>, may: impl Fn() -> bool) {
    mend(&folder);
    let (tell, told) = std::sync::mpsc::channel();
    let hearing = std::thread::spawn(move || listen(tell));
    let ear = told.recv().unwrap_or(0);
    let mut down: Option<Instant> = None;
    // The window the user had in front last, and the dialog it was given back from.
    let (mut user, mut gave) = (0, 0);
    while !over.load(Ordering::Relaxed) {
        let (window, used) = *watched.lock().unwrap_or_else(|e| e.into_inner());
        let idle = used.is_none_or(|at| at.elapsed() > IDLE);
        let mut worn = worn();
        if let Some(w) = worn.as_ref() {
            let now = front();
            // A click in the taskbar brings the dialog to the front and not the window under it.
            let dialog = over_it().iter().find(|o| o.0 == now).map(|o| o.1);
            if !there(w.window) || w.window != window || idle || !may() { if let Some(w) = worn.take() { put_away(w); } }
            else if w.since.elapsed() > EARLY && now == w.window || dialog.is_some_and(|at| at.elapsed() > EARLY) { if let Some(w) = worn.take() { show_again(w); } }
            else if dialog.is_some() { if gave != now { gave = now; give_back(user); } }
            else {
                user = now;
                // What was not heard of, or has made itself visible again.
                every(|o| if visible(o) && hers(o, window) && !clear(o) { if marked(o).is_some() { solid(o, 0); } else { cover(o); } });
            }
            down = None;
        } else if window != 0 && !idle && there(window) && minimized(window) && may() {
            let since = *down.get_or_insert_with(Instant::now);
            if since.elapsed() >= DOWN { drop(worn); let _ = hide(window, &folder); down = None; }
        } else {
            down = None;
            // One that was hidden just as its window came back.
            if !over_it().is_empty() { uncover_all(); }
        }
        show::rest(Duration::from_millis(if down.is_some() { 10 } else { 25 }));
    }
    if let Some(w) = worn().take() { put_away(w); }
    unsafe { PostThreadMessageW(ear, WM_QUIT, 0, 0); }
    let _ = hearing.join();
    uncover_all();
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

    /// A window with a button that makes a dialog over it, as a program does: made first, shown after.
    fn asks() -> (usize, mpsc::Receiver<usize>) {
        let (tell, told) = mpsc::channel();
        let (made, dialogs) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "Static\0".encode_utf16().collect();
            let new = |over: HWND, kind: u32, x: i32| CreateWindowExW(WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), kind, x, 100, 300, 200, over, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            let w = new(std::ptr::null_mut(), WS_OVERLAPPEDWINDOW, -3000);
            ShowWindow(w, SW_SHOWNOACTIVATE);
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
                if m.message == WM_APP {
                    let d = new(w, WS_POPUP | WS_CAPTION, -2950);
                    // What a dialog does before it shows takes much longer. It answers others meanwhile.
                    show::rest(Duration::from_millis(60));
                    ShowWindow(d, SW_SHOWNOACTIVATE);
                    made.send(d as usize).unwrap();
                }
                DispatchMessageW(&m);
            }
        });
        (told.recv().unwrap(), dialogs)
    }
    #[test]
    fn what_opens_over_a_hidden_window_is_hidden_too() {
        let _turn = crate::windows_of_a_test();
        let folder = std::env::temp_dir().join(format!("tephra-veil-over-{}", std::process::id())).join("v");
        std::fs::create_dir_all(&folder).unwrap();
        let (w, dialogs) = asks();
        let ask = || { unsafe { PostMessageW(w as _, WM_APP, 0, 0); } dialogs.recv().unwrap() };
        let shows = |d: usize| visible(d) && !clear(d);
        let until = |what: &dyn Fn() -> bool| { for _ in 0..300 { if what() { return true; } sleep(Duration::from_millis(10)); } false };
        // Not hidden yet: a dialog there is as any other.
        let first = ask();
        assert!(shows(first) && marked(first).is_none());
        let was = style(first);
        let (watched, over) = (Watched::new(Mutex::new((w, Some(Instant::now())))), Arc::new(AtomicBool::new(false)));
        let serving = { let (folder, watched, over) = (folder.clone(), watched.clone(), over.clone()); std::thread::spawn(move || serve(folder, watched, over, || true)) };
        unsafe { ShowWindow(w as _, SW_SHOWMINNOACTIVE); }
        assert!(until(&|| !minimized(w) && clear(w)) && until(&|| visible(first)));
        assert!(!shows(first), "one that was open stays hidden");
        let next = ask();
        assert!(visible(next) && clear(next), "hidden before it showed");
        assert!(style(next) & WS_EX_TRANSPARENT as isize == 0 && crate::quiet::picture(next).is_ok(), "the model still finds and sees it");
        // The helper ends.
        over.store(true, Ordering::Relaxed);
        serving.join().unwrap();
        assert!(minimized(w) && [first, next].iter().all(|d| marked(*d).is_none() && style(*d) == was));
        // Ended by force: nothing but the marks on the windows is left.
        hide(w, &folder).unwrap();
        assert!(until(&|| visible(next)) && !shows(first) && !shows(next));
        *worn() = None;
        over_it().clear();
        HOST.store(0, Ordering::Relaxed);
        mend(&folder);
        assert!(minimized(w) && [first, next].iter().all(|d| marked(*d).is_none() && style(*d) == was));
        unsafe { ShowWindow(w as _, SW_RESTORE); }
        assert!(until(&|| shows(first) && shows(next)), "they come back with the window");
        // Another window of the program is the user's.
        assert!(!hers(window(), w));
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}
