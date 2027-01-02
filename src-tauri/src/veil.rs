//! Lets the user minimize the window the model works in without stopping it. A minimized program draws nothing, so once
//! Windows has minimized the window, it is opened again where nobody sees it: fully see-through, behind everything, and with
//! clicks going through it. A click on its button in the taskbar brings it to the front, and it is back at once.
//!
//! How the window was is written into a file before anything is changed. Whoever finds that file without the helper that wrote
//! it puts the window back, so none stays invisible after a crash.
//!
//! What opens over that window, such as "Save as" or a right-click menu, is a window of its own. It is made see-through the moment it is made, before its
//! program shows it. How it was is kept with the window itself, as a file would take too long.
use crate::readout::show;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Arc, Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, OpenProcess, SetThreadPriority, WaitForSingleObject, PROCESS_SYNCHRONIZE, THREAD_PRIORITY_TIME_CRITICAL};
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
const MENU: &str = "#32768";
/// The part of a program that a menu of Windows was opened for, or 0. Nothing owns such a menu itself.
fn asker(menu: usize) -> usize {
    let mut t: GUITHREADINFO = unsafe { std::mem::zeroed() };
    t.cbSize = size_of::<GUITHREADINFO>() as u32;
    if unsafe { GetGUIThreadInfo(thread(menu), &mut t) } != 0 { t.hwndMenuOwner as usize } else { 0 }
}
/// Whether a window belongs to the hidden one. Office gives some of its dialogs to a window that is never seen. Those count only while the
/// program has no other window open, as they could be the user's there.
fn hers(window: usize, host: usize) -> bool {
    let menu = crate::quiet::class(window) == MENU;
    let mut w = if menu { unsafe { GetAncestor(asker(window) as _, GA_ROOT) as usize } } else { above(window) };
    if w == 0 || ["IME", "MSCTFIME UI"].contains(&crate::quiet::class(window).as_str()) { return false; }
    let mut unseen = true;
    for _ in 0..6 { if w == host { return true; } if w == 0 { break; } unseen &= !visible(w); w = above(w); }
    if menu || !unseen || thread(window) != thread(host) { return false; }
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
/// Hides one once more. Windows lets a menu appear by and by, and when that was under way already, it takes the see-through style off at its end.
fn again(window: usize) {
    let now = style(window);
    if now & WS_EX_LAYERED as isize == 0 { dress(window, now | WS_EX_LAYERED as isize); }
    solid(window, 0);
}
fn uncover(window: usize) {
    let Some((_, was)) = marked(window) else { return };
    unsafe { RemovePropW(window as _, mark().as_ptr()); }
    let layers = was & WS_EX_LAYERED as isize != 0;
    // One that was see-through in parts draws itself anew, such as a shadow.
    if layers { dress(window, was & !(WS_EX_LAYERED as isize)); dress(window, was); }
    let framed = unsafe { GetWindowLongPtrW(window as _, GWL_STYLE) } as u32 & WS_CAPTION == WS_CAPTION;
    if !layers || framed || crate::quiet::class(window) == MENU { solid(window, 255); }
    if !layers { dress(window, was); }
}
/// Closes the menus that are open over the hidden window, as they would stand on the screen without it.
fn fold() {
    let open = || { let mut all = vec![]; every(|w| if marked(w).is_some_and(|(helper, _)| !works(helper)) && visible(w) && crate::quiet::class(w) == MENU { all.push(w); }); all };
    for menu in open() { let by = asker(menu); if by != 0 { unsafe { PostMessageW(by as _, WM_CANCELMODE, 0, 0); } } }
    for _ in 0..30 { if open().is_empty() { break; } sleep(Duration::from_millis(10)); }
}
/// Whether nobody is meant to see this menu: it is hidden here, or this runs on a desktop that is not the user's.
fn unseen(menu: usize) -> bool { marked(menu).is_some() || !crate::windows::users_desktop() }
/// Where a menu lies that is off every screen, as minimized windows do.
const AWAY: i32 = -32000;
fn lay(menu: usize, x: i32, y: i32) { unsafe { SetWindowPos(menu as _, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE); } }
/// Takes a menu that nobody sees off every screen before one of its items is chosen. Windows lets the chosen item fade for a third of a
/// second, as a picture that belongs to no window: it stood on the user's screen although the menu was see-through, and even when the menu
/// was on another desktop. It is drawn where the item lies, and so it is not seen there.
pub fn away(menu: usize) { if unseen(menu) { lay(menu, AWAY, AWAY); } }
/// The same for a key that may choose an item. A menu that stays open afterwards gets its place back.
pub struct Away(Vec<(usize, i32, i32)>);
impl Away {
    pub fn before(target: usize, keys: &[String]) -> Away {
        let mut all = vec![];
        let chooses = matches!(keys, [k] if k.chars().count() == 1 || ["enter", "return", "space"].contains(&k.as_str()));
        if chooses && asker(target) != 0 {
            every(|m| if thread(m) == thread(target) && visible(m) && crate::quiet::class(m) == MENU && unseen(m) { let [x, y, ..] = crate::quiet::frame(m); all.push((m, x, y)); });
            // Enter on an item with a menu of its own opens that one beside it.
            if keys[0].chars().count() > 1 && all.iter().any(|m| crate::quiet::opens(m.0)) { all.clear(); }
            for m in &all { lay(m.0, AWAY, AWAY); }
        }
        Away(all)
    }
}
impl Drop for Away {
    fn drop(&mut self) {
        let open = |m: usize| there(m) && visible(m);
        for _ in 0..15 { if !self.0.iter().any(|m| open(m.0)) { return; } sleep(Duration::from_millis(10)); }
        for (m, x, y) in &self.0 { if open(*m) { lay(*m, *x, *y); } }
    }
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
        // Each moment that this waits for a busy processor, a menu can be seen. It has little to do, so it holds up nobody.
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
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
    fold();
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
                every(|o| if visible(o) && hers(o, window) && !clear(o) { if marked(o).is_some() { again(o); } else { cover(o); } });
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
        let fresh = over_it().iter().any(|o| o.1.elapsed() < EARLY);
        show::rest(Duration::from_millis(if fresh { 3 } else if down.is_some() { 10 } else { 25 }));
    }
    if let Some(w) = worn().take() { put_away(w); }
    unsafe { PostThreadMessageW(ear, WM_QUIT, 0, 0); }
    let _ = hearing.join();
    uncover_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_UNAWARE};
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

    /// Where the menu of `offers` was put last, and what Windows does with its messages.
    static LIES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    /// Whether it was taken away before the item was chosen. Where the two sides count in other pixels, the number is not quite AWAY.
    fn gone() -> bool { LIES.load(Ordering::Relaxed) < -10000 }
    static MENUS: AtomicUsize = AtomicUsize::new(0);
    /// Keeps the menus of this thread off every screen from the moment they are made, so that nothing of them can be seen whatever a test does.
    /// One that cannot be kept there is not made at all.
    unsafe extern "system" fn off(code: i32, window: usize, about: isize) -> isize {
        unsafe extern "system" fn place(w: HWND, m: u32, a: usize, l: LPARAM) -> isize { unsafe {
            if m == WM_WINDOWPOSCHANGING {
                let p = &mut *(l as *mut WINDOWPOS);
                if p.flags & SWP_NOMOVE == 0 { if p.x > -8000 { p.x -= 9000; } LIES.store(p.x, Ordering::Relaxed); }
            }
            CallWindowProcW(std::mem::transmute::<usize, WNDPROC>(MENUS.load(Ordering::Relaxed)), w, m, a, l)
        } }
        unsafe {
            if code == HCBT_CREATEWND as i32 && crate::quiet::class(window) == MENU {
                (*(*(about as *mut CBT_CREATEWNDW)).lpcs).x = -9000;
                let was = SetWindowLongPtrW(window as _, GWLP_WNDPROC, place as *const () as isize) as usize;
                if was == 0 || was == place as *const () as usize { return 1; }
                MENUS.store(was, Ordering::Relaxed);
            }
            CallNextHookEx(std::ptr::null_mut(), code, window, about)
        }
    }
    /// A window with a field that opens a menu of Windows, and what was chosen in it.
    fn offers(scale: Option<DPI_AWARENESS_CONTEXT>) -> (usize, mpsc::Receiver<i32>) {
        let (tell, told) = mpsc::channel();
        let (chose, chosen) = mpsc::channel();
        let scale = scale.map(|s| s as usize);
        std::thread::spawn(move || unsafe {
            if let Some(s) = scale { SetThreadDpiAwarenessContext(s as _); }
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let new = |class: &str, kind: u32, x: i32, over: HWND| CreateWindowExW(if over.is_null() { WS_EX_TOOLWINDOW } else { 0 }, wide(class).as_ptr(), wide("offers").as_ptr(), kind, x, if over.is_null() { 100 } else { 0 }, 300, 200, over, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            let w = new("Static", WS_OVERLAPPEDWINDOW, -3000, std::ptr::null_mut());
            let field = new("Edit", WS_CHILD | WS_VISIBLE, 0, w);
            assert!(!SetWindowsHookExW(WH_CBT, Some(off), std::ptr::null_mut(), GetCurrentThreadId()).is_null());
            let menu = CreatePopupMenu();
            for n in 1..4 { AppendMenuW(menu, MF_STRING, n, wide(&format!("Choice {n}")).as_ptr()); }
            ShowWindow(w, SW_SHOWNOACTIVATE);
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
                if m.message == WM_APP { chose.send(TrackPopupMenu(menu, TPM_RETURNCMD, 40, 40, 0, field, std::ptr::null())).unwrap(); }
                DispatchMessageW(&m);
            }
        });
        (told.recv().unwrap(), chosen)
    }
    #[test]
    fn a_menu_of_a_hidden_window_is_hidden_and_still_works() {
        const SEEN: Duration = Duration::from_millis(16);
        let _turn = crate::windows_of_a_test();
        let folder = std::env::temp_dir().join(format!("tephra-veil-menu-{}", std::process::id())).join("v");
        std::fs::create_dir_all(&folder).unwrap();
        let (w, chosen) = offers(None);
        let until = |what: &dyn Fn() -> bool| { for _ in 0..300 { if what() { return true; } sleep(Duration::from_millis(10)); } false };
        let menu = || { let mut found = 0; every(|m| if thread(m) == thread(w) && crate::quiet::class(m) == MENU && visible(m) { found = m; }); found };
        let (watched, over) = (Watched::new(Mutex::new((w, Some(Instant::now())))), Arc::new(AtomicBool::new(false)));
        let serving = { let (folder, watched, over) = (folder.clone(), watched.clone(), over.clone()); std::thread::spawn(move || serve(folder, watched, over, || true)) };
        // Also when this fails: one that goes on would disturb the next test.
        struct Ends(Arc<AtomicBool>, Option<std::thread::JoinHandle<()>>);
        impl Drop for Ends { fn drop(&mut self) { self.0.store(true, Ordering::Relaxed); if let Some(t) = self.1.take() { let _ = t.join(); } } }
        let serving = Ends(over, Some(serving));
        unsafe { ShowWindow(w as _, SW_SHOWMINNOACTIVE); }
        assert!(until(&|| !minimized(w) && clear(w)));
        // Windows makes and shows a menu in one go, so it is there for a moment before it is hidden: shorter than one picture of the screen.
        unsafe { PostMessageW(w as _, WM_APP, 0, 0); }
        let asked = Instant::now();
        let mut m = 0;
        while m == 0 && asked.elapsed() < Duration::from_secs(3) { m = menu(); }
        let shown = Instant::now();
        while !clear(m) && shown.elapsed() < Duration::from_secs(1) {}
        let seen = shown.elapsed();
        println!("a menu was seen for {:.1} ms", seen.as_secs_f64() * 1000.0);
        assert!(m != 0 && seen < SEEN, "the menu was seen for {seen:?}");
        // Windows lets a menu appear by and by, and where that was under way already it takes the style off once more. All of it counts.
        let (mut all, mut last) = (seen, Instant::now());
        while shown.elapsed() < Duration::from_millis(400) { let now = Instant::now(); if !clear(m) { all += now - last; } last = now; }
        println!("in all it was seen for {:.1} ms", all.as_secs_f64() * 1000.0);
        assert!(all < SEEN && clear(m), "the menu was seen for {all:?}");
        assert!(crate::quiet::picture(m).is_ok(), "the model sees it");
        let [x, y, wide, high] = crate::quiet::frame(m);
        crate::quiet::click(m, crate::quiet::Way::Plain, (x + wide / 2, y + high / 2), "left", 1, Duration::from_millis(50), false, &|| false).unwrap();
        assert_eq!(chosen.recv_timeout(Duration::from_secs(3)), Ok(2));
        assert!(gone(), "the chosen item fades where no screen is");
        // The same with the keyboard, where a menu that stays open keeps its place.
        unsafe { PostMessageW(w as _, WM_APP, 0, 0); }
        assert!(until(&|| menu() != 0 && clear(menu())));
        let place = crate::quiet::frame(menu());
        for k in ["down", "c"] { crate::quiet::press(w, &[k.to_string()], Duration::from_millis(50), &|| false).unwrap(); }
        assert_eq!(crate::quiet::frame(menu()), place);
        crate::quiet::press(w, &["enter".to_string()], Duration::from_millis(50), &|| false).unwrap();
        assert_eq!((chosen.recv_timeout(Duration::from_secs(3)), gone()), (Ok(2), true));
        // One that is open when the work ends is closed, and does not stay on the screen without its window.
        unsafe { PostMessageW(w as _, WM_APP, 0, 0); }
        assert!(until(&|| menu() != 0));
        drop(serving);
        assert!(menu() == 0 && minimized(w));
        assert_eq!(chosen.recv_timeout(Duration::from_secs(3)), Ok(0));
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    /// The program and Tephra may each count in real pixels or in those of a program that Windows enlarges. A wrong item could delete something.
    #[test]
    fn the_item_that_is_meant_is_chosen_at_any_scale() {
        let _turn = crate::windows_of_a_test();
        let scales = [DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_UNAWARE];
        let before = unsafe { SetThreadDpiAwarenessContext(scales[0]) };
        let mut wrong = vec![];
        for (n, program) in scales.into_iter().enumerate() {
            let (w, chosen) = offers(Some(program));
            for (t, tephra) in scales.into_iter().enumerate() { for item in 1..=3 {
                unsafe { SetThreadDpiAwarenessContext(tephra); PostMessageW(w as _, WM_APP, 0, 0); }
                let (asked, mut m) = (Instant::now(), 0);
                while m == 0 && asked.elapsed() < Duration::from_secs(3) { every(|o| if thread(o) == thread(w) && crate::quiet::class(o) == MENU && visible(o) { m = o; }); }
                sleep(Duration::from_millis(50));
                let [x, y, wide, high] = crate::quiet::frame(m);
                let at = (x + wide / 2, y + high * (2 * item - 1) / 6);
                let other = crate::quiet::pick(m, at, &format!("Choice {}", item % 3 + 1));
                if other.is_ok() { wrong.push(format!("program {n}, Tephra {t}: pressed {item} under another name")); let _ = chosen.recv_timeout(Duration::from_secs(3)); continue; }
                let done = crate::quiet::pick(m, at, &format!("Choice {item}"));
                let got = if done.is_ok() { chosen.recv_timeout(Duration::from_secs(3)) } else { unsafe { PostMessageW(asker(m) as _, WM_CANCELMODE, 0, 0); } chosen.recv_timeout(Duration::from_secs(3)) };
                if got == Ok(item) && !gone() { wrong.push(format!("program {n}, Tephra {t}: {item} was chosen on a screen")); }
                if got != Ok(item) { wrong.push(format!("program {n}, Tephra {t}: {got:?} and not {item}, {done:?}")); }
            } }
            unsafe { PostMessageW(w as _, WM_CLOSE, 0, 0); }
        }
        unsafe { SetThreadDpiAwarenessContext(before); }
        assert!(wrong.is_empty(), "{wrong:#?}");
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
