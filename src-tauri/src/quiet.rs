//! Sees and uses one window without the user's mouse, keyboard or front window, also when it is behind others.
//!
//! The window gets the same messages Windows itself would send it. Programs differ in what they make of them, so there are
//! ways to do it, and the one that worked is kept for each program:
//! - Plain: move, press, let go. Browsers and many games.
//! - Held: SDL asks where the mouse is and puts its cursor there whenever the messages stop, so they must not stop until the
//!   click is over. Measured on Balatro: 28 of 30 clicks landed this way, and none without it.
//! - Real: programs that take only the real mouse, such as Paint in Windows 11.
//!
//! A program that runs as administrator takes messages only from another one that does. Windows says nothing about it.
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way { Plain, Held, Real }
impl Way {
    pub fn name(self) -> &'static str { match self { Way::Plain => "plain", Way::Held => "held", Way::Real => "real" } }
    pub fn named(name: &str) -> Option<Self> { [Way::Plain, Way::Held, Way::Real].into_iter().find(|w| w.name() == name) }
    /// The way to try after this one changed nothing.
    pub fn next(self) -> Option<Self> { match self { Way::Plain => Some(Way::Held), Way::Held => Some(Way::Real), Way::Real => None } }
}
/// The way to begin with for a program that is not known yet.
pub fn guess(window: usize) -> Way { if class(window).starts_with("SDL") { Way::Held } else { Way::Plain } }

pub fn class(window: usize) -> String {
    let mut name = [0u16; 200];
    let n = unsafe { GetClassNameW(window as _, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}
fn process(window: usize) -> u32 { let mut id = 0; unsafe { GetWindowThreadProcessId(window as _, &mut id) }; id }
pub fn frame(window: usize) -> [i32; 4] {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(window as _, &mut r); }
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

pub const FROZEN: &str = "THIS PROGRAM IS FROZEN: it does not answer, so there is no picture of it. What you do there now does not arrive, and what it was just doing may not have happened. Do not repeat it. Tell the user in one sentence, then call wait with 10 seconds and see. If it is still frozen after that, ask whether to go on waiting or to close it. ";
/// Whether a program still takes messages. Windows waits for one that does not, without an end, when it is asked for its picture.
pub fn answers(window: usize) -> bool {
    /// One that did not answer the last time is not waited for that long again.
    static SILENT: AtomicUsize = AtomicUsize::new(0);
    let (mut r, most) = (0usize, if SILENT.load(Ordering::Relaxed) == window { 150 } else { 2000 });
    let does = unsafe { SendMessageTimeoutW(window as _, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, most, &mut r) != 0 || IsWindow(window as _) == 0 };
    SILENT.store(if does { 0 } else { window }, Ordering::Relaxed);
    does
}
/// The first part of a window that holds a point, such as the ribbon of Excel without its sheet, or the window itself.
pub fn part_at(window: usize, x: i32, y: i32) -> usize { match inner(window, x, y) { 0 => window, part => part } }
/// Waits until a program that was started a moment ago has nothing more to do, 10 seconds at most. LibreOffice takes keys while it still loads,
/// but works on them and shows them seconds later. A model then types all of it again.
pub fn started(window: usize) {
    use windows_sys::Win32::{Foundation::{CloseHandle, FILETIME}, System::{SystemInformation::GetSystemTimeAsFileTime, Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION}}};
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window as _, &mut id) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
    if process.is_null() { return; }
    let all = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    // When it began, and how long it has worked, in parts of 100 nanoseconds.
    let times = || unsafe { let mut t: [FILETIME; 4] = std::mem::zeroed(); let [a, b, c, d] = &mut t; if GetProcessTimes(process, a, b, c, d) == 0 { (0, 0) } else { (all(t[0]), all(t[2]) + all(t[3])) } };
    let now = || unsafe { let mut f: FILETIME = std::mem::zeroed(); GetSystemTimeAsFileTime(&mut f); all(f) };
    let (began, mut calm, (born, mut worked)) = (Instant::now(), 0, times());
    while calm < 3 && began.elapsed() < Duration::from_secs(10) && now().saturating_sub(born) < 30 * 10_000_000 {
        sleep(Duration::from_millis(250));
        let more = times().1;
        calm = if more.saturating_sub(worked) < 400_000 { calm + 1 } else { 0 };
        worked = more;
    }
    unsafe { CloseHandle(process); }
}
/// What a window shows, also behind others, as rows of blue, green, red and nothing, with its width and height on the screen.
/// A minimized window shows nothing.
pub fn picture(window: usize) -> Result<(Vec<u8>, i32, i32), String> {
    /// Also what a program draws with the graphics card.
    const ALL: PRINT_WINDOW_FLAGS = 2;
    let [_, _, wide, high] = frame(window);
    if unsafe { IsIconic(window as _) } != 0 || wide <= 0 || high <= 0 { return Err("That window is minimized, so it shows nothing.".into()); }
    if !answers(window) { return Err(FROZEN.into()); }
    let mut pixels = vec![0u8; wide as usize * high as usize * 4];
    let done = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let (dc, bitmap) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, wide, high));
        let before = SelectObject(dc, bitmap);
        let drawn = PrintWindow(window as _, dc, ALL) != 0;
        SelectObject(dc, before);
        let mut form: BITMAPINFO = std::mem::zeroed();
        form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let lines = GetDIBits(dc, bitmap, 0, high as u32, pixels.as_mut_ptr() as _, &mut form, DIB_RGB_COLORS);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
        drawn && lines == high
    };
    if !done { return Err("Windows did not give a picture of that window.".into()); }
    // A program that Windows enlarges draws itself at its own size, into the top left corner.
    let dpi = |d: u32| if d == 0 { 96 } else { d as i64 };
    let (own, real) = unsafe { (dpi(GetDpiForWindow(window as _)), dpi(screen_dpi(window))) };
    if own < real { pixels = enlarge(&pixels, wide as usize, high as usize, own as f64 / real as f64); }
    Ok((pixels, wide, high))
}
unsafe fn screen_dpi(window: usize) -> u32 {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (0, 0);
    unsafe { GetDpiForMonitor(MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y); }
    x
}
/// Spreads the top left part of a picture over all of it. `part` is how much of each side it takes.
fn enlarge(from: &[u8], wide: usize, high: usize, part: f64) -> Vec<u8> {
    let mut to = vec![0; from.len()];
    let across: Vec<usize> = (0..wide).map(|x| ((x as f64 * part) as usize).min(wide - 1) * 4).collect();
    for (y, row) in to.chunks_exact_mut(wide * 4).enumerate() {
        let line = ((y as f64 * part) as usize).min(high - 1) * wide * 4;
        for (x, p) in row.chunks_exact_mut(4).enumerate() { p.copy_from_slice(&from[line + across[x]..line + across[x] + 4]); }
    }
    to
}

/// The same as ChildWindowFromPointEx. That one finds nothing in a window that Tephra hides, which is see-through and lets clicks through, so
/// every click in a minimized program went to its frame and was lost.
fn inner(window: usize, x: i32, y: i32) -> usize {
    let mut at = unsafe { GetWindow(window as _, GW_CHILD) } as usize;
    while at != 0 {
        let r = frame(at);
        if x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]
            && unsafe { IsWindowVisible(at as _) != 0 && IsWindowEnabled(at as _) != 0 && GetWindowLongPtrW(at as _, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT == 0 } { return at; }
        at = unsafe { GetWindow(at as _, GW_HWNDNEXT) } as usize;
    }
    0
}
/// The part of a window that takes the mouse at a point of the desktop. Parts of another process only draw.
fn part(window: usize, x: i32, y: i32) -> usize {
    let mut at = window;
    for _ in 0..20 {
        let mut p = POINT { x, y };
        let mut inner = unsafe {
            ScreenToClient(at as _, &mut p);
            ChildWindowFromPointEx(at as _, p, CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT) as usize
        };
        if inner == 0 && at == window { inner = self::inner(window, x, y); }
        if inner == 0 || inner == at || process(inner) != process(window) { break; }
        at = inner;
    }
    at
}

/// Two numbers in one, as mouse messages carry their point.
fn pair(low: i32, high: i32) -> isize { ((high as u16 as u32) << 16 | low as u16 as u32) as i32 as isize }
fn within(window: usize, x: i32, y: i32) -> isize {
    let mut p = POINT { x, y };
    unsafe { ScreenToClient(window as _, &mut p); }
    pair(p.x, p.y)
}
const DENIED: &str = "Windows does not let Tephra use that window. If it runs as administrator, the user can turn on \"Run as administrator\" in Tephra's Settings.";
const BUSY: &str = "That program is too busy to take it right now. Wait a moment, look, and do it again if it is still needed.";
fn post(window: usize, message: u32, w: usize, l: isize) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED};
    let began = Instant::now();
    loop {
        if unsafe { PostMessageW(window as _, message, w, l) } != 0 { return Ok(()); }
        let why = unsafe { GetLastError() };
        if unsafe { IsWindow(window as _) } == 0 { return Err("that window is closed.".into()); }
        if why == ERROR_ACCESS_DENIED { return Err(DENIED.into()); }
        // Its queue is full, which passes as soon as it reads on.
        if began.elapsed() > Duration::from_millis(1500) { return Err(BUSY.into()); }
        sleep(Duration::from_millis(5));
    }
}

/// Between a move and the press, so that a button notices the mouse first.
const NOTICE: Duration = Duration::from_millis(80);
/// How long the held way sends moves before a press and after it.
const BEFORE: Duration = Duration::from_millis(60);
const AFTER: Duration = Duration::from_millis(80);

/// Sends moves around a point again and again. A move to the very same point may be left out, so it wavers a little. Not without any
/// pause: a slow game would have thousands of them before it when the press comes, and notice it late or not at all.
fn keep(target: usize, x: i32, y: i32, held: usize, time: Duration) -> Result<(), String> {
    let end = Instant::now() + time;
    while Instant::now() < end {
        for d in -4..=4 {
            // A full queue takes no more for a moment, which is no refusal.
            unsafe { PostMessageW(target as _, WM_MOUSEMOVE, held, within(target, x + d, y)); }
        }
        sleep(Duration::from_millis(2));
    }
    Ok(())
}

/// Holds a program to a point for a while. Windows and the user's own mouse send it moves as well, and a program that goes
/// by the last one would take the press for the wrong place.
fn hold_to(target: usize, l: isize, held: usize, time: Duration) -> Result<(), String> {
    let end = Instant::now() + time;
    loop {
        post(target, WM_MOUSEMOVE, held, l)?;
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() { return Ok(()); }
        sleep(left.min(Duration::from_millis(15)));
    }
}

/// What a mouse message says about the buttons that are down.
const LEFT: usize = 1;
const RIGHT: usize = 2;
const MIDDLE: usize = 16;

/// Presses at one point and lets go at another, both on the desktop, with the points in between.
/// Waits, unless there is a reason to go on at once.
fn wait_or(time: Duration, enough: &dyn Fn() -> bool) {
    let end = Instant::now() + time;
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) { if enough() { return; } sleep(left.min(Duration::from_millis(15))); }
}
fn stroke(window: usize, way: Way, from: (i32, i32), to: (i32, i32), button: &str, hold: Duration, double: bool, enough: &dyn Fn() -> bool) -> Result<(), String> {
    let (down, up, twice, held) = match button {
        "right" => (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_RBUTTONDBLCLK, RIGHT),
        "middle" => (WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MBUTTONDBLCLK, MIDDLE),
        _ => (WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, LEFT),
    };
    let target = part(window, from.0, from.1);
    let at = |p: (i32, i32)| within(target, p.0, p.1);
    if way == Way::Held { post(target, WM_MOUSEMOVE, 0, at(from))?; keep(target, from.0, from.1, 0, BEFORE)?; } else { hold_to(target, at(from), 0, NOTICE)?; }
    post(target, if double { twice } else { down }, held, at(from))?;
    let steps = if from == to { 0 } else { 24 };
    let each = hold / (steps + 1);
    for n in 0..=steps {
        let along = |a: i32, b: i32| if steps == 0 { a } else { a + ((b - a) as i64 * n as i64 / steps as i64) as i32 };
        let p = (along(from.0, to.0), along(from.1, to.1));
        if way == Way::Held { keep(target, p.0, p.1, held, each)?; } else { if n > 0 { post(target, WM_MOUSEMOVE, held, at(p))?; } wait_or(each, enough); }
    }
    // The button must come up again whatever happened, or the program thinks it is held for ever.
    let mut done = post(target, up, 0, at(to));
    for _ in 0..50 {
        if done.is_ok() { break; }
        if unsafe { IsWindow(target as _) } == 0 { return Ok(()); }
        sleep(Duration::from_millis(10));
        done = post(target, up, 0, at(to));
    }
    if way == Way::Held { keep(target, to.0, to.1, 0, AFTER)?; }
    done
}

/// The item of an open menu at a point. Each side may count in real pixels or in the smaller ones of a program that Windows enlarges, so
/// the point is found by where it lies in the menu, which is the same in both.
fn item_at(menu: usize, items: usize, at: (i32, i32)) -> i32 {
    let mine = frame(menu);
    unsafe {
        let before = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(menu as _));
        let its = frame(menu);
        let along = |n: usize, p: i32| its[n] + ((p - mine[n]) as i64 * its[n + 2] as i64 / mine[n + 2].max(1) as i64) as i32;
        let found = MenuItemFromPoint(std::ptr::null_mut(), items as _, POINT { x: along(0, at.0), y: along(1, at.1) });
        SetThreadDpiAwarenessContext(before);
        found
    }
}
/// Whether an item, as the menu writes it, has this name. The letter for the keyboard is marked in it, and a shortcut may stand behind it.
/// One that is drawn by its program has no words.
fn is_called(item: &str, name: &str) -> bool {
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let first = |s: &str| bare(s.split('\t').next().unwrap_or_default());
    bare(item).is_empty() || first(item) == first(name) || bare(item) == bare(name)
}
/// Whether the item that is selected in a menu has a menu of its own.
pub fn opens(menu: usize) -> bool {
    let mut items = 0;
    unsafe {
        SendMessageTimeoutW(menu as _, 0x1E1, 0, 0, SMTO_ABORTIFHUNG, 1000, &mut items); // MN_GETHMENU
        items != 0 && (0..GetMenuItemCount(items as _)).any(|n| GetMenuState(items as _, n as u32, MF_BYPOSITION) & MF_HILITE != 0 && !GetSubMenu(items as _, n).is_null())
    }
}
/// Chooses the item at a point of a menu, and only if it is the one of this name.
pub fn pick(menu: usize, at: (i32, i32), name: &str) -> Result<(), String> { choose(menu, at, true, Some(name)) }
/// A menu of Windows itself listens only to the real mouse, but it can be told which item is meant, and takes Enter for it.
/// Enter goes to whatever is selected, so the menu is asked first: a wrong item could delete something.
fn choose(menu: usize, at: (i32, i32), take: bool, name: Option<&str>) -> Result<(), String> {
    const HANDLE: u32 = 0x1E1; // MN_GETHMENU
    const SELECT: u32 = 0x1E5; // MN_SELECTITEM
    let mut items = 0;
    unsafe { SendMessageTimeoutW(menu as _, HANDLE, 0, 0, SMTO_ABORTIFHUNG, 1000, &mut items); }
    let item = if items == 0 { -1 } else { item_at(menu, items, at) };
    if item < 0 { return Err("Nothing was pressed: there is no item of the menu at that point.".into()); }
    if let Some(name) = name {
        let mut words = [0u16; 300];
        let n = unsafe { GetMenuStringW(items as _, item as u32, words.as_mut_ptr(), words.len() as i32, MF_BYPOSITION) };
        let there = String::from_utf16_lossy(&words[..n.max(0) as usize]);
        if !is_called(&there, name) { return Err(format!("Nothing was pressed: at that place of the menu is \"{}\" and not \"{name}\". Look at the menu again.", there.replace('&', "").replace('\t', " "))); }
    }
    let chosen = || unsafe { GetMenuState(items as _, item as u32, MF_BYPOSITION) } & MF_HILITE != 0;
    post(menu, SELECT, item as usize, 0)?;
    if !take { return Ok(()); }
    sleep(NOTICE);
    let began = Instant::now();
    while !chosen() {
        if began.elapsed() > Duration::from_secs(1) { return Err("Nothing was pressed: the menu did not take that item. Look at it again.".into()); }
        sleep(Duration::from_millis(2));
    }
    if unsafe { GetSubMenu(items as _, item) }.is_null() { crate::veil::away(menu); }
    post(menu, WM_KEYDOWN, VK_RETURN as usize, 1)?;
    // The menu may be gone by now, which is what it was chosen for.
    let _ = post(menu, WM_KEYUP, VK_RETURN as usize, 0xC000_0001);
    Ok(())
}
/// Between two clicks on the same spot that are meant as two.
const APART: Duration = Duration::from_millis(100);
/// `double` says whether every second click is the second half of a double click. Of four quick clicks
/// that were sent as two double ones, a game counted two.
/// Returns how many of the clicks were carried out. `enough` ends them early, and lets go of a button that is held.
pub fn click(window: usize, way: Way, at: (i32, i32), button: &str, count: usize, hold: Duration, double: bool, enough: &dyn Fn() -> bool) -> Result<usize, String> {
    if class(window) == "#32768" { return choose(window, at, true, None).map(|_| count); }
    for n in 0..count.max(1) {
        if n > 0 && enough() { return Ok(n); }
        if n > 0 && !double { sleep(APART); }
        stroke(window, way, at, at, button, hold, double && n % 2 == 1, enough)?;
    }
    Ok(count.max(1))
}
pub fn drag(window: usize, way: Way, from: (i32, i32), to: (i32, i32), time: Duration) -> Result<(), String> { stroke(window, way, from, to, "left", time, false, &|| false) }
pub fn hover(window: usize, way: Way, at: (i32, i32)) -> Result<(), String> {
    if class(window) == "#32768" { return choose(window, at, false, None); }
    let target = part(window, at.0, at.1);
    post(target, WM_MOUSEMOVE, 0, within(target, at.0, at.1))?;
    if way == Way::Held { keep(target, at.0, at.1, 0, Duration::from_millis(300))?; }
    Ok(())
}
/// Keeps the mouse on a point until this is dropped. A program of the held way looks up where the mouse is, so what it shows
/// there, such as a description, would be gone before the picture is taken. Measured with SDL: 0 of 4 without this, 4 of 4
/// with it. Firefox shows it anyway, so the plain way does without the wait.
pub struct Resting(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for Resting { fn drop(&mut self) { self.0.store(true, std::sync::atomic::Ordering::Relaxed); } }
/// What is shown there gets this long to appear.
pub const SHOWS: Duration = Duration::from_millis(500);
pub fn rest(window: usize, way: Way, at: (i32, i32)) -> Option<Resting> {
    if way != Way::Held { return None; }
    let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ends, began) = (over.clone(), Instant::now());
    std::thread::spawn(move || {
        let target = part(window, at.0, at.1);
        while !ends.load(std::sync::atomic::Ordering::Relaxed) && began.elapsed() < Duration::from_secs(10) {
            let _ = keep(target, at.0, at.1, 0, Duration::from_millis(20));
        }
    });
    Some(Resting(over))
}
/// Turns the wheel by so many steps. This message carries its point on the desktop.
pub fn wheel(window: usize, way: Way, at: (i32, i32), direction: &str, steps: i32) -> Result<(), String> {
    let (message, by) = match direction { "up" => (WM_MOUSEWHEEL, 120), "down" => (WM_MOUSEWHEEL, -120), "left" => (WM_MOUSEHWHEEL, -120), _ => (WM_MOUSEHWHEEL, 120) };
    hover(window, way, at)?;
    sleep(Duration::from_millis(30));
    let target = part(window, at.0, at.1);
    for _ in 0..steps.max(1) {
        post(target, message, (by as i16 as u16 as usize) << 16, pair(at.0, at.1))?;
        if way == Way::Held { keep(target, at.0, at.1, 0, Duration::from_millis(20))?; } else { sleep(Duration::from_millis(15)); }
    }
    Ok(())
}

/// Lets a window that is in front follow the model's mouse instead of the user's.
///
/// Many programs, games above all, look up where the real mouse is in every frame, but only while their window is the one in
/// front. Behind another they go by the messages they get. So for as long as this lives, an invisible window is
/// the one in front. The program stays where it is and as visible as before, and the user's mouse is not touched.
/// Read from GameMaker's own code: in front it calls `GetCursorPos`, otherwise it takes the point of the last message.
pub struct Aside { window: usize, stand: usize, pub tick: Option<u32> }
/// A few frames, in which the program notices the change.
const FRAMES: Duration = Duration::from_millis(70);
impl Aside {
    /// None if the window is not in front, so that there is nothing to do. An error if Windows does not allow it, as a click
    /// would then land at the user's mouse.
    pub fn begin(window: usize) -> Result<Option<Self>, String> {
        if front() != window || alone() { return Ok(None); }
        let stand = stand().ok_or("Windows gave no window for it.")?;
        for _ in 0..3 {
            // Windows lets only the program that had the last input change the window in front. An empty movement is one.
            let tick = send_mouse(MOUSEEVENTF_MOVE, 0).ok().flatten();
            FOLLOWS.store(window, Ordering::Relaxed);
            unsafe { SetForegroundWindow(stand as _); }
            for _ in 0..30 {
                if front() == stand { sleep(FRAMES); return Ok(Some(Aside { window, stand, tick })); }
                sleep(Duration::from_millis(5));
            }
            if front() != window { return Ok(None); }
        }
        Err("the window kept following the user's mouse. Try once more.".into())
    }
    /// Stays for as long as the model works in the window, and gives the front back once the user moves their mouse in it or
    /// goes to another window. Their keys reach the program meanwhile. Changing over for every single click made the game miss
    /// some of them, and its own cursor jumped to the user's mouse after each. From behind it had taken 88 steps without a miss.
    pub fn linger(self) -> Lingering { self.stay(true) }
    /// The same for a game that can be seen but is behind another window: the shield lies right above it, and nothing comes to the
    /// front. Windows tells such a game of the user's movements as well.
    pub fn cover(window: usize) -> Option<Lingering> {
        let stand = stand()?;
        FOLLOWS.store(window, Ordering::Relaxed);
        Some(Aside { window, stand, tick: None }.stay(false))
    }
    fn stay(self, fronted: bool) -> Lingering {
        let (window, over, alive, place) = (self.window, Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)), Place::default());
        let (ends, lives, at) = (over.clone(), alive.clone(), place.clone());
        let thread = std::thread::spawn(move || {
            // Taken whole, so that the window gets the front back when this ends.
            let aside = self;
            let still = cursor_pos();
            let mut n = 0u32;
            TAKEN.store(false, Ordering::Relaxed);
            let (mut covers, mut rested) = ([0; 4], Instant::now());
            let goes_on = || if fronted { front() == aside.stand } else { front() != aside.window && unsafe { IsIconic(aside.window as _) } == 0 };
            while !ends.load(Ordering::Relaxed) && goes_on() && unsafe { IsWindow(aside.window as _) } != 0 {
                // Windows tells a window of every movement over it, also one behind. In a game that fills the screen the user's mouse
                // is always over it, so without a shield each little movement of theirs would fight with the model's mouse.
                let inside = client(aside.window);
                // Other windows may have come between them.
                let above = !fronted && !right_above(aside.stand, aside.window);
                if inside != covers || above { shield(aside.stand, inside, if fronted { 0 } else { aside.window }); covers = inside; }
                // Their click goes through and gives them the window.
                if TAKEN.load(Ordering::Relaxed) { break; }
                if at.lock().unwrap_or_else(|e| e.into_inner()).is_none() { rested = Instant::now(); }
                let mouse = cursor_pos();
                if rested.elapsed() > IDLE && mouse != still && mouse.is_some_and(|p| holds(frame(aside.window), p)) { break; }
                if n % 10 == 0 {
                    let at = at.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some((target, p)) = *at { let _ = post(target, WM_MOUSEMOVE, 0, within(target, p.0, p.1)); }
                }
                n += 1;
                sleep(Duration::from_millis(15));
            }
            shield(aside.stand, NOWHERE, 0);
            lives.store(false, Ordering::Relaxed);
        });
        Lingering { window, fronted, over, alive, place, thread: Some(thread) }
    }
}
fn holds([left, top, wide, high]: [i32; 4], (x, y): (i32, i32)) -> bool { x >= left && y >= top && x < left + wide && y < top + high }
/// The part of a window the mouse rests in, and where.
type Place = Arc<std::sync::Mutex<Option<(usize, (i32, i32))>>>;
/// The model's own mouse in a window that would follow the user's. Dropping this gives the window back first.
pub struct Lingering { pub window: usize, /** Whether the shield is the window in front, which takes real keys for the game. */ pub fronted: bool, over: Arc<AtomicBool>, alive: Arc<AtomicBool>, place: Place, thread: Option<std::thread::JoinHandle<()>> }
impl Lingering {
    pub fn alive(&self) -> bool { self.alive.load(Ordering::Relaxed) }
    /// Where the mouse rests between two actions, or that one is under way, which says itself where it is.
    pub fn rests(&self, at: Option<(usize, (i32, i32))>) { *self.place.lock().unwrap_or_else(|e| e.into_inner()) = at; }
}
impl Drop for Lingering {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}
/// After this long without an action, the user's mouse is no longer kept from the window.
const IDLE: Duration = Duration::from_secs(60);
const NOWHERE: [i32; 4] = [-32000, -32000, 1, 1];
/// The inside of a window on the desktop, without its title bar and edges, which stay the user's.
fn client(window: usize) -> [i32; 4] {
    let (mut r, mut p) = (unsafe { std::mem::zeroed::<RECT>() }, POINT { x: 0, y: 0 });
    unsafe { GetClientRect(window as _, &mut r); ClientToScreen(window as _, &mut p); }
    if r.right <= 0 || r.bottom <= 0 { NOWHERE } else { [p.x, p.y, r.right, r.bottom] }
}
/// Whether nothing that can be seen lies between the two. Windows gives every window an invisible helper that may.
fn right_above(stand: usize, window: usize) -> bool {
    let mut next = stand;
    for _ in 0..200 {
        next = unsafe { GetWindow(next as _, GW_HWNDNEXT) } as usize;
        if next == window { return true; }
        if next == 0 || unsafe { IsWindowVisible(next as _) } != 0 { return false; }
    }
    false
}
/// Lays the invisible window over a place, or takes it away again: above all others, or right above one, so that what lies over
/// that one stays in reach.
fn shield(stand: usize, [x, y, wide, high]: [i32; 4], above: usize) {
    unsafe {
        let mut after = if above == 0 { HWND_TOP } else { GetWindow(above as _, GW_HWNDPREV) };
        // Beside one that is always on top it would become one as well.
        if !after.is_null() && GetWindowLongPtrW(after, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 { after = HWND_TOP; }
        if after as usize == stand { after = GetWindow(stand as _, GW_HWNDPREV); }
        SetWindowPos(stand as _, after, x, y, wide, high, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        // With a window that is always on top right over the game, there is none to go behind, and Windows raises nothing for a
        // program that is not in front. The game then goes below the shield: the two only change places.
        if above != 0 && after == HWND_TOP && !right_above(stand, above) {
            const STAY: u32 = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            SetWindowPos(stand as _, above as _, 0, 0, 0, 0, STAY);
            SetWindowPos(above as _, stand as _, 0, 0, 0, 0, STAY | SWP_ASYNCWINDOWPOS);
        }
    }
}
/// Whether the user clicked in the window that is shielded.
static TAKEN: AtomicBool = AtomicBool::new(false);
/// The window that the invisible one stands in for. A key the user presses in that moment is meant for it.
static FOLLOWS: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn pass_on(w: HWND, message: u32, a: WPARAM, l: LPARAM) -> LRESULT {
    if [WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP].contains(&message) {
        let to = FOLLOWS.load(Ordering::Relaxed);
        if to != 0 { let _ = post(to, message, a, l); }
        return 0;
    }
    // What the user clicks is meant for the window below, at the same point of the desktop. Mere movements are kept from it.
    let clicks = [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEWHEEL];
    if clicks.contains(&message) || message == WM_MOUSEMOVE {
        let to = FOLLOWS.load(Ordering::Relaxed);
        let held = a & (LEFT | RIGHT | MIDDLE) != 0;
        if to != 0 && (message != WM_MOUSEMOVE || held) {
            let mut p = POINT { x: (l & 0xffff) as i16 as i32, y: (l >> 16 & 0xffff) as i16 as i32 };
            if message != WM_MOUSEWHEEL { unsafe { ClientToScreen(w, &mut p); } }
            let target = part(to, p.x, p.y);
            let _ = post(target, message, a, if message == WM_MOUSEWHEEL { l } else { within(target, p.x, p.y) });
            // It is theirs once they let go of the button, so that the whole click arrives.
            unsafe { if [WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_MBUTTONDOWN].contains(&message) { SetCapture(w); } }
            if [WM_LBUTTONUP, WM_RBUTTONUP, WM_MBUTTONUP, WM_MOUSEWHEEL].contains(&message) { unsafe { ReleaseCapture(); } TAKEN.store(true, Ordering::Relaxed); }
        }
        return 0;
    }
    unsafe { DefWindowProcW(w, message, a, l) }
}
impl Drop for Aside {
    fn drop(&mut self) {
        // The program sees the end of the click first.
        sleep(FRAMES);
        // If the user has gone to another window meanwhile, they stay there.
        if front() == self.stand { unsafe { SetForegroundWindow(self.window as _); } }
    }
}
fn front() -> usize { unsafe { GetForegroundWindow() as usize } }
/// Whether a program has the whole screen for itself. It would minimize if another window came to the front.
fn alone() -> bool {
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN }
}
/// What the invisible window is called, so that what follows the window in front can leave it out.
pub const ASIDE: &str = "TephraAside";
/// The invisible window, made once. It lies beside all screens and has no button on the taskbar.
fn stand() -> Option<usize> {
    static STAND: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *STAND.get_or_init(|| {
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = ASIDE.encode_utf16().chain([0]).collect();
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(pass_on);
            c.lpszClassName = name.as_ptr();
            c.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
            RegisterClassW(&c);
            let w = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW, name.as_ptr(), std::ptr::null(), WS_POPUP, -32000, -32000, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            // One part in 255 cannot be seen, but unlike none at all it takes the mouse.
            if !w.is_null() { SetLayeredWindowAttributes(w, 0, 1, LWA_ALPHA); ShowWindow(w, SW_SHOWNOACTIVATE); }
            let _ = tell.send((!w.is_null()).then_some(w as usize));
            let mut m = std::mem::zeroed();
            while !w.is_null() && GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        told.recv().ok().flatten()
    })
}

/// Tick timestamp of the most recent mouse or keyboard input reported by Windows.
pub fn last_input_time() -> Option<u32> {
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    (unsafe { GetLastInputInfo(&mut info) } != 0).then_some(info.dwTime)
}
fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}
fn should_restore(cur: (i32, i32), placed: (i32, i32)) -> bool {
    (cur.0 - placed.0).abs() <= 16 && (cur.1 - placed.1).abs() <= 16
}
/// Restores the real cursor only if it is still near where Tephra placed it, so user motion is never overridden.
pub fn restore_cursor(orig: (i32, i32), placed: (i32, i32)) {
    if cursor_pos().is_some_and(|cur| should_restore(cur, placed)) {
        unsafe { SetCursorPos(orig.0, orig.1); }
    }
}
fn send_mouse(flags: u32, data: u32) -> Result<Option<u32>, String> {
    let mut input: INPUT = unsafe { std::mem::zeroed() };
    input.r#type = INPUT_MOUSE;
    input.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    if unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) } == 0 {
        return Err(DENIED.into());
    }
    Ok(last_input_time())
}
/// Fast foreground click using SetCursorPos + SendInput (multi-monitor exact pixels, zero focus steal).
pub fn front_click(at: (i32, i32), button: &str, count: usize, hold: Duration) -> Result<Option<u32>, String> {
    let (down, up) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    let orig = cursor_pos();
    unsafe { SetCursorPos(at.0, at.1); }
    let mut tick = send_mouse(MOUSEEVENTF_MOVE, 0)?;
    sleep(Duration::from_millis(35));
    if cursor_pos().is_some_and(|c| !should_restore(c, at)) { return Err("the user moved the mouse.".into()); }
    for n in 0..count.max(1) {
        if n > 0 { sleep(Duration::from_millis(40)); }
        send_mouse(down, 0)?;
        sleep(hold);
        tick = send_mouse(up, 0)?;
    }
    sleep(Duration::from_millis(30));
    if let Some(o) = orig { restore_cursor(o, at); }
    Ok(tick)
}
/// Fast foreground drag using SetCursorPos + SendInput.
pub fn front_drag(from: (i32, i32), to: (i32, i32), time: Duration) -> Result<Option<u32>, String> {
    let orig = cursor_pos();
    unsafe { SetCursorPos(from.0, from.1); }
    send_mouse(MOUSEEVENTF_MOVE, 0)?;
    sleep(Duration::from_millis(35));
    if cursor_pos().is_some_and(|c| !should_restore(c, from)) { return Err("the user moved the mouse.".into()); }
    let tick = send_mouse(MOUSEEVENTF_LEFTDOWN, 0)?;
    let steps = 24;
    let each = (time / steps as u32).max(Duration::from_millis(5));
    for n in 1..=steps {
        let along = |a: i32, b: i32| a + ((b - a) as i64 * n as i64 / steps as i64) as i32;
        let p = (along(from.0, to.0), along(from.1, to.1));
        unsafe { SetCursorPos(p.0, p.1); }
        let _ = send_mouse(MOUSEEVENTF_MOVE, 0);
        sleep(each);
    }
    let up = send_mouse(MOUSEEVENTF_LEFTUP, 0);
    sleep(Duration::from_millis(30));
    if let Some(o) = orig { restore_cursor(o, to); }
    up.map(|t| t.or(tick))
}
/// Moves the real cursor to `at` for hover tooltips; returns `(orig, placed)` to restore after capture.
pub fn front_hover(at: (i32, i32)) -> Result<(Option<((i32, i32), (i32, i32))>, Option<u32>), String> {
    let orig = cursor_pos();
    unsafe { SetCursorPos(at.0, at.1); }
    let tick = send_mouse(MOUSEEVENTF_MOVE, 0)?;
    Ok((orig.map(|o| (o, at)), tick))
}
/// Fast foreground scroll using SetCursorPos + SendInput.
pub fn front_wheel(at: (i32, i32), direction: &str, steps: i32) -> Result<Option<u32>, String> {
    let (flag, by) = match direction {
        "up" => (MOUSEEVENTF_WHEEL, 120i32),
        "down" => (MOUSEEVENTF_WHEEL, -120i32),
        "left" => (MOUSEEVENTF_HWHEEL, -120i32),
        _ => (MOUSEEVENTF_HWHEEL, 120i32),
    };
    let orig = cursor_pos();
    unsafe { SetCursorPos(at.0, at.1); }
    let mut tick = send_mouse(MOUSEEVENTF_MOVE, 0)?;
    sleep(Duration::from_millis(25));
    if cursor_pos().is_some_and(|c| !should_restore(c, at)) { return Err("the user moved the mouse.".into()); }
    for _ in 0..steps.max(1) {
        tick = send_mouse(flag, by as u32)?;
        sleep(Duration::from_millis(15));
    }
    sleep(Duration::from_millis(20));
    if let Some(o) = orig { restore_cursor(o, at); }
    Ok(tick)
}

/// The small window in which Excel has a cell written. It is shown only meanwhile.
fn in_cell(target: usize) -> Option<usize> {
    if class(target) != "EXCEL7" { return None; }
    let name: Vec<u16> = "EXCEL6".encode_utf16().chain([0]).collect();
    Some(unsafe { FindWindowExW(GetParent(target as _), std::ptr::null_mut(), name.as_ptr(), std::ptr::null()) } as usize).filter(|e| *e != 0)
}
/// Whether there is a key of that name.
pub fn known(key: &str) -> bool { code(key).is_some() || ["win", "windows", "cmd", "meta"].contains(&key) }
/// Waits until a program has done with the keys it got. Excel takes the letter that belongs to a Tab out of the queue itself, and when it was
/// slow, that was the first letter of what was typed next: "ales in euros". A question gets its answer only between two keys, and one that
/// is asked while a key is worked on is answered in the middle of it, so it is asked until the answers come at once.
fn taken(target: usize, enough: &dyn Fn() -> bool) {
    let (began, mut quick) = (Instant::now(), 0);
    while quick < 3 && began.elapsed() < Duration::from_secs(4) {
        let (asked, mut r) = (Instant::now(), 0usize);
        unsafe { SendMessageTimeoutW(target as _, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 2000, &mut r); }
        // A game answers once in each picture, which at thirty a second is every 33 ms.
        quick = if asked.elapsed() < Duration::from_millis(45) { quick + 1 } else { 0 };
        if quick == 0 && enough() { break; }
        sleep(Duration::from_millis(3));
    }
}
/// Waits until a program has worked on so many messages that were put in its queue. It answers a question before the next of them, so one answer
/// does not say that they are done, but there is at least one of them between two answers.
fn settle(target: usize, sent: usize) {
    for _ in 0..=sent.min(300) {
        let mut r = 0usize;
        if unsafe { SendMessageTimeoutW(target as _, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 1000, &mut r) } == 0 { return; }
        sleep(Duration::from_millis(1));
    }
}
/// While this lives, no key is held in the keyboard state of a program's thread. A thread begins with what the user holds at that moment, and gets it
/// again whenever another that was joined to it leaves, but behind other windows it never hears that they let go. With Ctrl down there Word
/// made no new lines and a page took no letters (2027-01-01). The real keyboard is not touched.
struct Free { target: usize, me: u32, it: u32, sent: usize }
impl Free {
    fn of(target: usize) -> Option<Self> { unsafe {
        let (me, it) = (GetCurrentThreadId(), GetWindowThreadProcessId(target as _, std::ptr::null_mut()));
        if me == it || AttachThreadInput(me, it, 1) == 0 { return None; }
        let mut was = [0u8; 256];
        GetKeyboardState(was.as_mut_ptr());
        SetKeyboardState(only(was, &[]).as_ptr());
        Some(Self { target, me, it, sent: 2 })
    } }
}
impl Drop for Free { fn drop(&mut self) { settle(self.target, self.sent); unsafe { AttachThreadInput(self.me, self.it, 0); } } }
/// Types text into the part that was used last. If `enough` ends it early, says how many letters were typed.
pub fn text(target: usize, words: &str, gap: Duration, enough: &dyn Fn() -> bool) -> Result<Option<usize>, String> {
    let editor = in_cell(target);
    // The field of Windows 11's Notepad makes a new line only for the key, not for its letter.
    let by_key = class(target).to_lowercase().starts_with("richedit");
    let web = class(target).to_lowercase().contains("chrome");
    taken(target, enough);
    // A field of Windows takes its text as a whole. Letter by letter, the one of Windows 11's Notepad changed the order of two of them in
    // every third text: 0171 became 1071.
    if by_key || class(target).eq_ignore_ascii_case("edit") {
        const EM_REPLACESEL: u32 = 0xC2;
        let (all, mut done): (Vec<char>, usize) = (words.replace("\r\n", "\n").chars().collect(), 0);
        for part in all.chunks(200) {
            if enough() { return Ok(Some(done)); }
            // The old field wants both signs for a new line.
            let text: String = part.iter().collect::<String>().replace('\n', if by_key { "\r" } else { "\r\n" });
            let (wide, mut r): (Vec<u16>, usize) = (text.encode_utf16().chain([0]).collect(), 0);
            if unsafe { SendMessageTimeoutW(target as _, EM_REPLACESEL, 1, wide.as_ptr() as isize, SMTO_ABORTIFHUNG, 3000, &mut r) } == 0 { return Err("the field did not take the text.".into()); }
            done += part.len();
        }
        return Ok(None);
    }
    let mut free = Free::of(target);
    // A table as one text: a tab goes to the next cell and a new line to the next row, as when it is pasted. As letters both were lost, and
    // twelve cells stood in one without a word.
    let sheet = class(target) == "EXCEL7" || class(target) == "SALFRAME" && words.contains('\t');
    for (n, c) in words.replace("\r\n", "\n").chars().enumerate() {
        if let Some(f) = &mut free { f.sent += 1; }
        if enough() { return Ok(Some(n)); }
        if sheet && (c == '\t' || c == '\n') {
            drop(free.take());
            press(target, &[if c == '\t' { "tab" } else { "enter" }.to_string()], Duration::from_millis(12), &|| false)?;
            taken(target, enough);
            free = Free::of(target);
            continue;
        }
        // The first letter opens the cell for writing, which can be seen. Without that it was lost, and it is typed again.
        if let (0, Some(editor), false) = (n, editor, c.is_control()) { if unsafe { IsWindowVisible(editor as _) } == 0 {
            for _ in 0..2 {
                for unit in c.encode_utf16(&mut [0; 2]) { post(target, WM_CHAR, *unit as usize, 1)?; }
                let sent = Instant::now();
                while unsafe { IsWindowVisible(editor as _) } == 0 && sent.elapsed() < Duration::from_millis(500) { sleep(Duration::from_millis(5)); }
                if unsafe { IsWindowVisible(editor as _) } != 0 { break; }
                taken(target, enough);
                // In a text box or the title of a chart, or if Excel is set to write above the sheet only, the letter arrives without that
                // window. It is typed again only if the line above the sheet is empty.
                if unsafe { IsWindowVisible(editor as _) } != 0 || crate::ask::formula(unsafe { GetAncestor(target as _, GA_ROOT) } as usize).is_none_or(|f| !f.is_empty()) { break; }
            }
            continue;
        } }
        // A page takes the sign for a new line only with its key. With Shift, as Enter alone sends the message in most chats.
        if c == '\n' && web { drop(free.take()); press(target, &["shift".to_string(), "enter".to_string()], Duration::from_millis(12), &|| false)?; free = Free::of(target); sleep(Duration::from_millis(12)); continue; }
        for unit in if c == '\n' { '\r' } else { c }.encode_utf16(&mut [0; 2]) { post(target, WM_CHAR, *unit as usize, 1)?; }
        sleep(if c == '\n' { gap.max(Duration::from_millis(12)) } else { gap });
    }
    Ok(None)
}
/// Takes out all that is in the field with the cursor. Windows' own fields select it themselves. Others get the keys for it,
/// as many as a name or a line of words has letters.
pub fn empty(target: usize) -> Result<(), String> {
    const EM_SETSEL: u32 = 0xB1;
    let kind = class(target).to_lowercase();
    if kind == "edit" || kind.starts_with("richedit") {
        post(target, EM_SETSEL, 0, -1)?;
        return post(target, WM_CLEAR, 0, 0);
    }
    // In a cell of LibreOffice what is typed takes the place of what was there, and the key that deletes opens a window.
    if kind.starts_with("sal") || kind == "excel7" { return Ok(()); }
    let press = |key: &str| press(target, &[key.to_string()], Duration::from_millis(12), &|| false);
    press("end")?;
    for _ in 0..80 { press("backspace")?; sleep(Duration::from_millis(6)); }
    Ok(())
}
/// The code of a key by its name, and whether it is one of those that were added to the first keyboards.
fn code(key: &str) -> Option<(u16, bool)> {
    const KEYS: &[(&str, u16, bool)] = &[("enter", VK_RETURN, false), ("return", VK_RETURN, false), ("esc", VK_ESCAPE, false), ("escape", VK_ESCAPE, false), ("space", VK_SPACE, false), ("tab", VK_TAB, false),
        ("backspace", VK_BACK, false), ("delete", VK_DELETE, true), ("del", VK_DELETE, true), ("insert", VK_INSERT, true), ("home", VK_HOME, true), ("end", VK_END, true),
        ("pageup", VK_PRIOR, true), ("pagedown", VK_NEXT, true), ("up", VK_UP, true), ("down", VK_DOWN, true), ("left", VK_LEFT, true), ("right", VK_RIGHT, true),
        ("alt", VK_MENU, false), ("ctrl", VK_CONTROL, false), ("control", VK_CONTROL, false), ("shift", VK_SHIFT, false)];
    if let Some(k) = KEYS.iter().find(|k| k.0 == key) { return Some((k.1, k.2)); }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)) { return Some((VK_F1 + n - 1, false)); }
    let mut all = key.chars();
    let (c, None) = (all.next()?, all.next()) else { return None };
    let found = unsafe { VkKeyScanW(c as u16) };
    // One that needs Shift is typed, not pressed.
    (c.is_ascii() && found >= 0 && found >> 8 == 0).then_some((found as u16 & 0xff, false))
}
/// The keys in "ctrl+shift++". The last plus is a key of its own: it was lost, only ctrl and shift went to Excel, and nobody was told. A sign
/// that needs Shift, together with others, is the key it is on, with Shift: that one is ctrl, shift and = on an American keyboard.
pub fn keys_in(text: &str) -> Vec<String> {
    let text = text.trim().to_lowercase();
    let (rest, plus) = match text.strip_suffix('+') { Some(rest) if rest.is_empty() || rest.trim_end().ends_with('+') => (rest, true), _ => (text.as_str(), false) };
    let mut all: Vec<String> = rest.split('+').map(|k| match k.trim() { "plus" => "+", "minus" => "-", k => k }.to_string()).filter(|k| !k.is_empty()).collect();
    if plus { all.push("+".into()); }
    let sign = all.last().filter(|_| all.len() > 1).and_then(|k| { let mut c = k.chars(); c.next().filter(|_| c.next().is_none()) }).filter(|c| c.is_ascii() && !c.is_alphanumeric());
    if let Some(found) = sign.map(|c| unsafe { VkKeyScanW(c as u16) }).filter(|f| *f >= 0 && f >> 8 == 1) {
        if let Some(c) = char::from_u32(unsafe { MapVirtualKeyW(found as u32 & 0xff, MAPVK_VK_TO_CHAR) } & 0xffff).filter(|c| c.is_ascii_graphic()) {
            all.pop();
            if !all.iter().any(|k| k == "shift") { all.push("shift".into()); }
            all.push(c.to_ascii_lowercase().to_string());
        }
    }
    all
}
/// Presses one key, or keys together.
/// Held longer, it repeats as a real one does. `enough` ends it early.
pub fn press(target: usize, keys: &[String], hold: Duration, enough: &dyn Fn() -> bool) -> Result<(), String> {
    /// How long a keyboard waits before a key repeats, and how often it then does.
    const REPEATS: (Duration, Duration) = (Duration::from_millis(400), Duration::from_millis(33));
    let [key] = keys else { return chord(target, keys, hold) };
    let _away = crate::veil::Away::before(target, keys);
    if ["win", "windows", "cmd", "meta"].contains(&key.as_str()) {
        return Err("The Windows key belongs to the user. The tool window opens, moves and sizes windows.".into());
    }
    let (key, extra) = code(key).ok_or(format!("There is no key named {key}."))?;
    let (down, up, with) = if key == VK_MENU { (WM_SYSKEYDOWN, WM_SYSKEYUP, 1isize << 29) } else { (WM_KEYDOWN, WM_KEYUP, 0) };
    let about = 1 | (unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC) } as isize & 0xff) << 16 | (extra as isize) << 24 | with;
    // A key that is held for long steers a game, which looks at the real keyboard or at the message alone.
    let _free = (hold < REPEATS.0).then(|| Free::of(target)).flatten();
    post(target, down, key as usize, about)?;
    let began = Instant::now();
    let mut next = REPEATS.0;
    while let Some(left) = hold.checked_sub(began.elapsed()).filter(|l| !l.is_zero()) {
        if enough() { break; }
        if began.elapsed() >= next { post(target, down, key as usize, about | 0x4000_0000)?; next += REPEATS.1; }
        sleep(left.min(Duration::from_millis(15)));
    }
    match post(target, up, key as usize, about | 0xC000_0000) {
        Err(_) if unsafe { IsWindow(target as _) } == 0 => Ok(()),
        other => other,
    }
}
/// Presses a key on the real keyboard, for a program that asks for that one. Only while its window is in front, or the shield over it,
/// which passes keys on, so it goes nowhere else.
pub fn front_press(window: usize, key: &str, hold: Duration, enough: &dyn Fn() -> bool) -> Result<Option<u32>, String> {
    let (code, extra) = code(key).ok_or(format!("There is no key named {key}."))?;
    let send = |up: bool| {
        let mut i: INPUT = unsafe { std::mem::zeroed() };
        i.r#type = INPUT_KEYBOARD;
        i.Anonymous.ki = KEYBDINPUT { wVk: code, wScan: unsafe { MapVirtualKeyW(code as u32, MAPVK_VK_TO_VSC) } as u16, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 } | if extra { KEYEVENTF_EXTENDEDKEY } else { 0 }, time: 0, dwExtraInfo: 0 };
        unsafe { SendInput(1, &i, std::mem::size_of::<INPUT>() as i32) != 0 }
    };
    let ours = || { let f = front(); f == window || FOLLOWS.load(Ordering::Relaxed) == window && stand() == Some(f) };
    if !ours() { return Err("that window is not in front.".into()); }
    if !send(false) { return Err(DENIED.into()); }
    let began = Instant::now();
    while began.elapsed() < hold && !enough() && ours() { sleep(Duration::from_millis(10)); }
    // Whatever happened meanwhile, a key must not stay down.
    send(true);
    Ok(last_input_time())
}
/// Presses keys together, such as ctrl+a. A program asks Windows whether Ctrl is down at the moment it gets the other key, so for
/// that moment it is down in the keyboard state of the program's own thread, which joining the two threads makes shared. The real
/// keyboard, and what the user types elsewhere, are not touched. AutoHotkey sends keys to windows behind others in the same way.
/// The state of the keyboard with these keys held and none that the user holds.
fn only(mut state: [u8; 256], held: &[(u16, u16)]) -> [u8; 256] {
    for k in [VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN] { state[k as usize] &= !0x80; }
    for (k, left) in held { state[*k as usize] = 0x80; state[*left as usize] = 0x80; }
    state
}
fn chord(target: usize, keys: &[String], hold: Duration) -> Result<(), String> {
    let (last, held) = keys.split_last().ok_or("There is no key.")?;
    let mut mods = vec![];
    for k in held {
        mods.push(match k.as_str() { "ctrl" | "control" => (VK_CONTROL, VK_LCONTROL), "shift" => (VK_SHIFT, VK_LSHIFT), "alt" => (VK_MENU, VK_LMENU),
            "win" | "windows" | "cmd" | "meta" => return Err("The Windows key belongs to the user. The tool window opens, moves and sizes windows.".into()),
            other => return Err(format!("Only ctrl, shift and alt go together with another key, not {other}.")) });
    }
    let (key, extra) = code(last).ok_or(format!("There is no key named {last}."))?;
    let (ctrl, alt) = (mods.iter().any(|m| m.0 == VK_CONTROL), mods.iter().any(|m| m.0 == VK_MENU));
    let scan = |k: u16| (unsafe { MapVirtualKeyW(k as u32, MAPVK_VK_TO_VSC) } as isize & 0xff) << 16;
    // With Alt alone these are messages of another kind, and say that it is down.
    let system = alt && !ctrl;
    let (down, up, with) = if system { (WM_SYSKEYDOWN, WM_SYSKEYUP, 1isize << 29) } else { (WM_KEYDOWN, WM_KEYUP, 0) };
    let about = |k: u16, extra: bool| 1 | scan(k) | (extra as isize) << 24 | with;
    unsafe {
        let (me, it) = (GetCurrentThreadId(), GetWindowThreadProcessId(target as _, std::ptr::null_mut()));
        if me == it || AttachThreadInput(me, it, 1) == 0 { return Err("That program does not take keys together in a window of your own.".into()); }
        let mut was = [0u8; 256];
        GetKeyboardState(was.as_mut_ptr());
        let now = only(was, &mods);
        SetKeyboardState(now.as_ptr());
        let mut done = Ok(());
        for (m, _) in &mods { done = done.and_then(|_| post(target, down, *m as usize, about(*m, false))); }
        done = done.and_then(|_| post(target, down, key as usize, about(key, extra)));
        sleep(hold);
        settle(target, mods.len() + 1);
        // It is let go whatever happened. If the key closed the window, that succeeded.
        let mut end = post(target, up, key as usize, about(key, extra) | 0xC000_0000);
        if done.is_ok() && end.is_err() && IsWindow(target as _) == 0 { end = Ok(()); }
        settle(target, 2);
        SetKeyboardState(was.as_ptr());
        for (m, _) in mods.iter().rev() { let _ = post(target, if system { WM_SYSKEYUP } else { WM_KEYUP }, *m as usize, 1 | scan(*m) | 0xC000_0000); }
        settle(target, mods.len());
        AttachThreadInput(me, it, 0);
        done.and(end)
    }
}
fn threads(window: usize) -> GUITHREADINFO {
    let mut about: GUITHREADINFO = unsafe { std::mem::zeroed() };
    about.cbSize = size_of::<GUITHREADINFO>() as u32;
    unsafe { let thread = GetWindowThreadProcessId(window as _, std::ptr::null_mut()); if thread != 0 { GetGUIThreadInfo(thread, &mut about); } }
    about
}
/// The window its program has in use, or 0 while another program is in front.
pub fn active(window: usize) -> usize { threads(window).hwndActive as usize }
/// Whether that is a part of the window which can be seen and takes keys itself. The newer parts of Windows 11 only pass them on.
pub fn part_of(part: usize, window: usize) -> bool {
    part != 0 && part != window && unsafe { GetAncestor(part as _, GA_ROOT) as usize == window && IsWindowVisible(part as _) != 0 } && process(part) == process(window)
        && !["Windows.UI.", "Microsoft.UI."].iter().any(|n| class(part).starts_with(n))
}
/// The part of a window that has the text cursor, as far as the program says. A click on a button or in a ribbon does not move it.
/// A browser that was minimized takes keys for its page again, but no shortcuts of its own such as Ctrl+S or Ctrl+L, until it is clicked or
/// hears that it is in use. These are messages to it alone, so the window in front stays.
pub fn in_use(window: usize) {
    const WM_ACTIVATE: u32 = 6;
    if unsafe { GetForegroundWindow() } as usize == window || !class(window).to_lowercase().contains("chrome") { return; }
    for on in [0, 1] { let mut r = 0usize; unsafe { SendMessageTimeoutW(window as _, WM_ACTIVATE, on, 0, SMTO_ABORTIFHUNG, 1000, &mut r); } }
}
pub fn focus(window: usize) -> Option<usize> { Some(threads(window).hwndFocus as usize).filter(|f| part_of(*f, window)) }
/// The part of an Office dialog that draws its buttons and takes the keys for them, or 0. The dialog itself takes none.
pub fn canvas(window: usize) -> usize {
    if class(window) != "NUIDialog" { return 0; }
    let name: Vec<u16> = "NetUIHWND".encode_utf16().chain([0]).collect();
    unsafe { FindWindowExW(window as _, std::ptr::null_mut(), name.as_ptr(), std::ptr::null()) as usize }
}
/// Gives a part of a window the text cursor within its program, which does not come to the front for it.
pub fn give(part: usize) { unsafe {
    let (me, it) = (GetCurrentThreadId(), GetWindowThreadProcessId(part as _, std::ptr::null_mut()));
    if me != it && AttachThreadInput(me, it, 1) != 0 { SetFocus(part as _); AttachThreadInput(me, it, 0); }
} }
/// What has to be asked to learn all that is in a window: the window itself, or each part of an Excel window. With a chart selected,
/// Excel leaves its sheet and even its ribbon out of what the window holds. The cells come last, as there are so many.
pub fn parts(window: usize) -> Vec<usize> {
    if class(window) != "XLMAIN" { return vec![window]; }
    let (mut list, mut last) = (vec![], 0usize);
    loop {
        last = unsafe { FindWindowExW(window as _, last as _, std::ptr::null(), std::ptr::null()) as usize };
        if last == 0 || list.len() > 60 { break; }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if unsafe { IsWindowVisible(last as _) != 0 && GetWindowRect(last as _, &mut r) != 0 } && r.right - r.left > 4 && r.bottom - r.top > 4 { list.push(last); }
    }
    list.sort_by_key(|w| class(*w) == "XLDESK");
    if list.is_empty() { vec![window] } else { list }
}
/// The part of an Excel window that holds the cells and charts.
pub fn cells(window: usize) -> Option<usize> {
    if class(window) != "XLMAIN" { return None; }
    let find = |within: usize, name: &str| { let name: Vec<u16> = name.encode_utf16().chain([0]).collect(); unsafe { FindWindowExW(within as _, std::ptr::null_mut(), name.as_ptr(), std::ptr::null()) as usize } };
    let desk = find(window, "XLDESK");
    if desk == 0 { None } else { Some(find(desk, "EXCEL7")).filter(|s| *s != 0) }
}
/// The sheet of Excel, if the keys would go to one of its panes or the ribbon, which take ctrl+s from the real keyboard only. The
/// cursor goes back to the sheet first, as without that the sheet leaves the shortcut lying. Only if Excel has a cursor at all, so
/// that it does not come to the front.
pub fn sheet(window: usize, target: usize) -> usize {
    if class(target) != "NetUIHWND" { return target; }
    let Some(sheet) = cells(window) else { return target };
    if focus(window).is_some() { unsafe {
        let (me, it) = (GetCurrentThreadId(), GetWindowThreadProcessId(window as _, std::ptr::null_mut()));
        if me != it && AttachThreadInput(me, it, 1) != 0 { SetFocus(sheet as _); AttachThreadInput(me, it, 0); sleep(Duration::from_millis(60)); }
    } }
    sheet
}
/// Where keys go in a window that does not say what has the text cursor: to the part at the point that was used last.
pub fn typing(window: usize, last: Option<(i32, i32)>) -> usize {
    let at = last.map_or(window, |(x, y)| part(window, x, y));
    // Word has no cursor at all after some of its dialogs. Its frame swallowed whole texts and shortcuts then, so they go to the page.
    if class(window) == "OpusApp" && class(at) != "_WwG" { page(window).unwrap_or(at) } else { at }
}
/// The page of a Word window.
fn page(window: usize) -> Option<usize> {
    let mut at = window;
    for name in ["_WwF", "_WwB", "_WwG"] {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        at = unsafe { FindWindowExW(at as _, std::ptr::null_mut(), wide.as_ptr(), std::ptr::null()) } as usize;
        if at == 0 { return None; }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Mutex};

    static HEARD: Mutex<Vec<(u32, usize, isize)>> = Mutex::new(Vec::new());
    /// How often a key other than Ctrl came while the program found Ctrl down.
    static CTRL: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn hear(window: windows_sys::Win32::Foundation::HWND, message: u32, w: usize, l: isize) -> isize {
        if (WM_MOUSEFIRST..=WM_MOUSEHWHEEL).contains(&message) || matches!(message, WM_KEYDOWN | WM_KEYUP | WM_CHAR | WM_SYSKEYDOWN | WM_SYSKEYUP) { HEARD.lock().unwrap().push((message, w, l)); }
        if message == WM_KEYDOWN && w != VK_CONTROL as usize && unsafe { GetKeyState(VK_CONTROL as i32) } < 0 { CTRL.fetch_add(1, Ordering::Relaxed); }
        unsafe { DefWindowProcW(window, message, w, l) }
    }
    /// The windows that can be seen between one and another behind it.
    fn between(upper: usize, lower: usize) -> Vec<usize> {
        let mut list = vec![];
        let mut next = unsafe { GetWindow(upper as _, GW_HWNDNEXT) } as usize;
        while next != 0 && next != lower { if unsafe { IsWindowVisible(next as _) } != 0 { list.push(next); } next = unsafe { GetWindow(next as _, GW_HWNDNEXT) } as usize; }
        if next == 0 { list.push(0); }
        list
    }
    #[test]
    fn a_menu_item_is_known_by_its_name() {
        for (item, name) in [("&Copy\tCtrl+C", "Copy"), ("&Copy\tCtrl+C", "Copy\tCtrl+C"), ("Save &As...", "Save As..."), ("", "Drawn by the program")] { assert!(is_called(item, name), "{item} {name}"); }
        for (item, name) in [("&Delete", "Copy"), ("Save &As...", "Save"), ("Save", "Save As...")] { assert!(!is_called(item, name), "{item} {name}"); }
    }
    /// Tephra makes a minimized window see-through and lets clicks through it. Windows then names none of its parts any more.
    #[test]
    fn a_click_in_a_hidden_window_reaches_the_field() {
        let _turn = crate::windows_of_a_test();
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let none = std::ptr::null_mut();
        unsafe {
            let w = CreateWindowExW(WS_EX_TOOLWINDOW, wide("Static").as_ptr(), wide("parts").as_ptr(), WS_OVERLAPPEDWINDOW, -3000, 100, 400, 300, none, none, none, std::ptr::null());
            let field = |y: i32, kind: u32| CreateWindowExW(0, wide("Edit").as_ptr(), wide("").as_ptr(), WS_CHILD | kind, 0, y, 200, 50, w, none, none, std::ptr::null()) as usize;
            let (upper, _unseen) = (field(0, WS_VISIBLE), field(60, 0));
            ShowWindow(w, SW_SHOWNOACTIVATE);
            let mut p = POINT { x: 20, y: 20 };
            ClientToScreen(w, &mut p);
            let w = w as usize;
            assert_eq!(part(w, p.x, p.y), upper);
            SetWindowLongPtrW(w as _, GWL_EXSTYLE, GetWindowLongPtrW(w as _, GWL_EXSTYLE) | (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize);
            SetLayeredWindowAttributes(w as _, 0, 0, LWA_ALPHA);
            assert_eq!((part(w, p.x, p.y), part(w, p.x, p.y + 60), part(w, p.x + 250, p.y)), (upper, w, w));
            DestroyWindow(w as _);
        }
    }
    /// The shield belongs right above the game. Above the user's other windows it would take the clicks meant for them.
    #[test]
    fn the_shield_stays_behind_what_lies_over_the_game() {
        let _turn = crate::windows_of_a_test();
        let game = window();
        let (browser, notes) = (window(), window());
        for w in [game, browser, notes] { unsafe { ShowWindow(w as _, SW_SHOWNOACTIVATE); SetWindowPos(w as _, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
        let s = stand().unwrap();
        let cover = Aside::cover(game).unwrap();
        for _ in 0..3 {
            sleep(Duration::from_millis(150));
            assert_eq!((between(s, game), between(browser, s), between(notes, browser)), (vec![], vec![], vec![]), "notes, browser, shield, game");
            // The user brings the other one to the front, and then the shield is still in its place.
            unsafe { SetWindowPos(s as _, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        }
        drop(cover);
        // The user clicked a small window that is always on top, with nothing else over the game. Windows then does not always raise the
        // shield, as Tephra is not the program in front.
        for w in [browser, notes] { unsafe { ShowWindow(w as _, SW_HIDE); } }
        unsafe { ShowWindow(notes as _, SW_SHOWNOACTIVATE); SetWindowPos(notes as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
        let second = window();
        unsafe { ShowWindow(second as _, SW_SHOWNOACTIVATE); }
        assert!(between(second, s).is_empty() || !between(second, s).contains(&0), "the game lies over where the shield is");
        let cover = Aside::cover(second).unwrap();
        sleep(Duration::from_millis(200));
        assert!(between(s, second).is_empty(), "right above the game");
        assert_eq!(unsafe { GetWindowLongPtrW(s as _, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST, 0, "and not always on top itself");
        drop(cover);
        for w in [game, second, notes] { unsafe { ShowWindow(w as _, SW_HIDE); } }
    }
    /// A window of our own that is never shown in front and writes down what it is told.
    fn window() -> usize {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "tephra quiet test\0".encode_utf16().collect();
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(hear);
            c.lpszClassName = name.as_ptr();
            RegisterClassW(&c);
            let w = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), WS_POPUP, -3000, 100, 400, 300, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            ShowWindow(w, SW_SHOWNOACTIVATE);
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        told.recv().unwrap()
    }

    /// The user may hold Shift while they type elsewhere, and Ctrl+S of the model would then be Ctrl+Shift+S.
    #[test]
    fn a_key_the_user_holds_is_not_part_of_the_models() {
        let mut was = [0u8; 256];
        for k in [VK_SHIFT, VK_RSHIFT, VK_MENU, VK_LMENU, VK_LWIN] { was[k as usize] = 0x80; }
        was[VK_CAPITAL as usize] = 1;
        let now = only(was, &[(VK_CONTROL, VK_LCONTROL)]);
        let down: Vec<usize> = (0..256).filter(|k| now[*k] & 0x80 != 0).collect();
        assert_eq!(down, [VK_CONTROL as usize, VK_LCONTROL as usize]);
        assert_eq!(now[VK_CAPITAL as usize], 1, "what is switched on stays on");
    }
    /// The letters and keys that came, each with what the program found held at that moment.
    static HELD: Mutex<Vec<(usize, Vec<u16>)>> = Mutex::new(Vec::new());
    /// A window that writes them down. Told WM_APP it takes Shift, Ctrl and Alt for held, told the one after it, it is busy for a while.
    fn holder() -> usize {
        unsafe extern "system" fn note(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
            const ALL: [u16; 3] = [VK_SHIFT, VK_CONTROL, VK_MENU];
            if matches!(m, WM_CHAR | WM_KEYDOWN) && !ALL.contains(&(a as u16)) { HELD.lock().unwrap().push((a, ALL.into_iter().filter(|k| GetKeyState(*k as i32) < 0).collect())); }
            if m == WM_APP { let mut s = [0u8; 256]; for k in ALL { s[k as usize] = 0x80; } SetKeyboardState(s.as_ptr()); return 0; }
            if m == WM_APP + 1 { sleep(Duration::from_millis(300)); return 0; }
            DefWindowProcW(w, m, a, l)
        }
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "tephra held test\0".encode_utf16().collect();
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(note);
            c.lpszClassName = name.as_ptr();
            RegisterClassW(&c);
            let w = CreateWindowExW(WS_EX_NOACTIVATE, name.as_ptr(), name.as_ptr(), WS_POPUP, -3000, 100, 40, 30, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        told.recv().unwrap()
    }
    fn held() -> Vec<(usize, Vec<u16>)> { sleep(Duration::from_millis(80)); std::mem::take(&mut *HELD.lock().unwrap()) }
    /// A program that is started while the user holds Ctrl has it down in its own state, and never hears that they let go. Word then made no new
    /// lines, and Ctrl+S with Shift is "Save as".
    #[test]
    fn a_key_that_stayed_down_in_a_program_changes_nothing_of_ours() {
        let _turn = crate::windows_of_a_test();
        let w = holder();
        let stuck = || unsafe { SendMessageW(w as _, WM_APP, 0, 0); };
        stuck();
        text(w, "a\n", Duration::from_millis(1), &|| false).unwrap();
        assert_eq!(held(), [(97, vec![]), (13, vec![])], "text");
        stuck();
        press(w, &["enter".into()], Duration::from_millis(5), &|| false).unwrap();
        assert_eq!(held(), [(13, vec![])], "a key alone");
        stuck();
        press(w, &["ctrl".into(), "s".into()], Duration::from_millis(5), &|| false).unwrap();
        assert_eq!(held(), [(83, vec![VK_CONTROL])], "a shortcut");
    }
    /// A program answers a question before it gets to the keys in its queue, and then the keys that belong to the shortcut were up again too early.
    #[test]
    fn a_busy_program_finds_the_keys_of_a_shortcut_down() {
        let _turn = crate::windows_of_a_test();
        let w = holder();
        for _ in 0..3 {
            post(w, WM_APP + 1, 0, 0).unwrap();
            press(w, &["ctrl".into(), "shift".into(), "s".into()], Duration::from_millis(5), &|| false).unwrap();
            assert_eq!(held(), [(83, vec![VK_SHIFT, VK_CONTROL])]);
        }
    }
    /// As Excel does it: it takes the letter that belongs to a key out of the queue itself. If it is slow, the next one is a letter of ours.
    #[test]
    fn a_slow_program_loses_no_letter_after_a_key() {
        static GOT: Mutex<String> = Mutex::new(String::new());
        unsafe extern "system" fn slow(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
            if m == WM_KEYDOWN {
                sleep(Duration::from_millis(250));
                let mut own: MSG = std::mem::zeroed();
                PeekMessageW(&mut own, w, WM_CHAR, WM_CHAR, PM_REMOVE);
                return 0;
            }
            if m == WM_CHAR { GOT.lock().unwrap().push(char::from_u32(a as u32).unwrap_or('?')); return 0; }
            DefWindowProcW(w, m, a, l)
        }
        let _turn = crate::windows_of_a_test();
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "tephra slow test\0".encode_utf16().collect();
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(slow);
            c.lpszClassName = name.as_ptr();
            RegisterClassW(&c);
            let w = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), WS_POPUP, -3000, 100, 40, 30, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            // No TranslateMessage, so the letter of the key itself never comes and only ours can be taken.
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        let w = told.recv().unwrap();
        for _ in 0..3 {
            press(w, &["tab".to_string()], Duration::from_millis(80), &|| false).unwrap();
            sleep(Duration::from_millis(60));
            text(w, "Sales", Duration::from_millis(15), &|| false).unwrap();
        }
        sleep(Duration::from_millis(900));
        assert_eq!(*GOT.lock().unwrap(), "SalesSalesSales");
    }
    #[test]
    fn a_window_is_used_without_the_mouse() {
        let _turn = crate::windows_of_a_test();
        let w = window();
        let mouse = || { let mut p = POINT { x: 0, y: 0 }; unsafe { GetCursorPos(&mut p); } (p.x, p.y) };
        let (front, _) = (unsafe { GetForegroundWindow() }, mouse());
        let heard = || { sleep(Duration::from_millis(150)); std::mem::take(&mut *HEARD.lock().unwrap()) };
        let kinds = |h: &[(u32, usize, isize)]| h.iter().map(|m| m.0).filter(|m| *m != WM_MOUSEMOVE).collect::<Vec<_>>();
        heard();
        click(w, Way::Plain, (-2900, 150), "left", 1, Duration::from_millis(20), true, &|| false).unwrap();
        let h = heard();
        assert_eq!(kinds(&h), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(h.iter().find(|m| m.0 == WM_LBUTTONDOWN).unwrap(), &(WM_LBUTTONDOWN, 1, pair(100, 50)), "in the window's own points");
        // Held: a move stands right before the press, right after it, and at the end.
        click(w, Way::Held, (-2900, 150), "right", 1, Duration::from_millis(40), true, &|| false).unwrap();
        let h = heard();
        assert_eq!(kinds(&h), [WM_RBUTTONDOWN, WM_RBUTTONUP]);
        let at = h.iter().position(|m| m.0 == WM_RBUTTONDOWN).unwrap();
        assert!(h[at - 1].0 == WM_MOUSEMOVE && h[at + 1] .0 == WM_MOUSEMOVE && h[at + 1].1 == 2 && h.last().unwrap().0 == WM_MOUSEMOVE);
        click(w, Way::Plain, (-2900, 150), "left", 2, Duration::from_millis(10), true, &|| false).unwrap();
        assert_eq!(kinds(&heard()), [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP]);
        drag(w, Way::Plain, (-2900, 150), (-2800, 200), Duration::from_millis(100)).unwrap();
        let h = heard();
        assert_eq!((h.last().unwrap().0, h.last().unwrap().2), (WM_LBUTTONUP, pair(200, 100)));
        assert!(h.iter().filter(|m| m.0 == WM_MOUSEMOVE && m.1 == 1).count() >= 20, "a line needs its points");
        wheel(w, Way::Plain, (-2900, 150), "down", 2).unwrap();
        let h = heard();
        assert_eq!(h.iter().filter(|m| m.0 == WM_MOUSEWHEEL && (m.1 >> 16) as u16 as i16 == -120 && m.2 == pair(-2900, 150)).count(), 2);
        text(w, "é\n", Duration::from_millis(1), &|| false).unwrap();
        assert_eq!(heard().iter().map(|m| (m.0, m.1)).collect::<Vec<_>>(), [(WM_CHAR, 0xe9), (WM_CHAR, 13)]);
        let left = std::cell::Cell::new(2);
        assert_eq!(text(w, "a😀b", Duration::ZERO, &|| { left.set(left.get() - 1); left.get() < 0 }), Ok(Some(2)));
        assert_eq!(heard().iter().filter(|m| m.0 == WM_CHAR).count(), 3, "a letter of two parts is never cut in half");
        // The shield lies over the inside of the window. The user's movements stay in it, and their click goes through at its point.
        let s = stand().unwrap();
        FOLLOWS.store(w, Ordering::Relaxed);
        TAKEN.store(false, Ordering::Relaxed);
        let inside = client(w);
        shield(s, inside, 0);
        assert_eq!(frame(s), inside);
        heard();
        let send = |m: u32, held: usize| { unsafe { SendMessageW(s as _, m, held, pair(60, 40)); } sleep(Duration::from_millis(60)); };
        send(WM_MOUSEMOVE, 0);
        assert!(heard().is_empty() && !TAKEN.load(Ordering::Relaxed), "a movement is no wish to take over");
        send(WM_LBUTTONDOWN, LEFT);
        assert!(!TAKEN.load(Ordering::Relaxed));
        send(WM_LBUTTONUP, 0);
        let h = heard();
        assert_eq!((kinds(&h), h[0].2), (vec![WM_LBUTTONDOWN, WM_LBUTTONUP], pair(60, 40)));
        assert!(TAKEN.load(Ordering::Relaxed));
        shield(s, NOWHERE, 0);
        // Behind another window it lies right above the game, and goes once the user has clicked.
        let cover = Aside::cover(w).unwrap();
        sleep(Duration::from_millis(200));
        assert_eq!((between(s, w), frame(s), cover.alive(), cover.fronted), (vec![], inside, true, false));
        assert_eq!(unsafe { GetForegroundWindow() }, front, "nothing comes to the front");
        heard();
        send(WM_MOUSEMOVE, 0);
        send(WM_LBUTTONDOWN, LEFT);
        send(WM_LBUTTONUP, 0);
        sleep(Duration::from_millis(200));
        assert_eq!(kinds(&heard()), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert!(!cover.alive() && frame(s)[0] == NOWHERE[0]);
        drop(cover);
        FOLLOWS.store(0, Ordering::Relaxed);
        press(w, &["a".into()], Duration::from_millis(700), &|| false).unwrap();
        let h = heard();
        assert!(h.iter().filter(|m| m.0 == WM_KEYDOWN && m.2 >> 30 & 1 == 1).count() >= 4, "a key that is held repeats");
        assert_eq!((h[0].2 >> 30 & 1, h.iter().filter(|m| m.0 == WM_KEYUP).count(), h.last().unwrap().0), (0, 1, WM_KEYUP));
        let began = Instant::now();
        press(w, &["a".into()], Duration::from_secs(9), &|| true).unwrap();
        assert!(began.elapsed() < Duration::from_secs(1) && heard().last().unwrap().0 == WM_KEYUP, "it is let go when the user speaks");
        press(w, &["down".into()], Duration::from_millis(10), &|| false).unwrap();
        let h = heard();
        assert_eq!((h[0].0, h[0].1, h[0].2 >> 24 & 1, h[1].0), (WM_KEYDOWN, VK_DOWN as usize, 1, WM_KEYUP));
        assert!(press(w, &["nokey".into()], Duration::ZERO, &|| false).is_err() && press(w, &["win".into(), "r".into()], Duration::ZERO, &|| false).is_err());
        // Together with Ctrl the program finds it down while it takes the other key, and up again afterwards.
        press(w, &["ctrl".into(), "s".into()], Duration::from_millis(30), &|| false).unwrap();
        let h = heard();
        assert_eq!(h.iter().map(|m| (m.0, m.1)).filter(|m| m.0 != WM_CHAR).collect::<Vec<_>>(), [(WM_KEYDOWN, VK_CONTROL as usize), (WM_KEYDOWN, b'S' as usize), (WM_KEYUP, b'S' as usize), (WM_KEYUP, VK_CONTROL as usize)]);
        assert_eq!(CTRL.load(Ordering::Relaxed), 1, "Ctrl was down for that one key alone");
        press(w, &["alt".into(), "left".into()], Duration::from_millis(30), &|| false).unwrap();
        let h = heard();
        assert!(h[1].0 == WM_SYSKEYDOWN && h[1].1 == VK_LEFT as usize && h[1].2 >> 29 & 1 == 1);
        press(w, &["s".into()], Duration::from_millis(30), &|| false).unwrap();
        assert_eq!(CTRL.load(Ordering::Relaxed), 1);
        heard();
        assert_eq!(unsafe { GetForegroundWindow() }, front, "the front window stays");
        let (pixels, wide, high) = picture(w).unwrap();
        assert_eq!((wide, high, pixels.len()), (400, 300, 480_000));
    }

    /// Where a program in front takes the mouse to be, instead of asking Windows, so that the test needs no real one.
    const REAL: isize = 0x0309_0309;
    static LANDED: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    /// Does what GameMaker does: the place comes from the real mouse in front, and from the messages behind.
    unsafe extern "system" fn play(window: windows_sys::Win32::Foundation::HWND, message: u32, w: usize, l: isize) -> isize {
        static TOLD: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
        use std::sync::atomic::Ordering::Relaxed;
        if message == WM_MOUSEMOVE { TOLD.store(l, Relaxed); }
        if message == WM_LBUTTONDOWN { LANDED.lock().unwrap().push(if front() == window as usize { REAL } else { TOLD.load(Relaxed) }); }
        unsafe { DefWindowProcW(window, message, w, l) }
    }
    /// Takes the front for three seconds, with a window nobody can see. A hidden desktop has no window in front at all, so this
    /// needs the user's own one: run it only when they agree.
    #[test]
    #[ignore]
    fn a_program_in_front_follows_the_models_mouse() {
        let _turn = crate::windows_of_a_test();
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "tephra front test\0".encode_utf16().collect();
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(play);
            c.lpszClassName = name.as_ptr();
            RegisterClassW(&c);
            let w = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW, name.as_ptr(), name.as_ptr(), WS_POPUP | WS_VISIBLE, -3000, 100, 400, 300, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            SetLayeredWindowAttributes(w, 0, 0, LWA_ALPHA);
            let _ = send_mouse(MOUSEEVENTF_MOVE, 0);
            SetForegroundWindow(w);
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        let w = told.recv().unwrap();
        sleep(Duration::from_millis(300));
        assert_eq!(front(), w, "the program is in front");
        let mouse = || { let mut p = POINT { x: 0, y: 0 }; unsafe { GetCursorPos(&mut p); } (p.x, p.y) };
        let was = mouse();
        let press = || { click(w, Way::Plain, (-2850, 180), "left", 1, Duration::from_millis(40), true, &|| false).unwrap(); sleep(Duration::from_millis(100)); std::mem::take(&mut *LANDED.lock().unwrap()) };
        assert_eq!(press(), [REAL], "without help the click lands at the user's mouse");
        for _ in 0..10 {
            let aside = Aside::begin(w).unwrap().expect("the front was taken");
            assert_eq!(press(), [pair(150, 80)], "now it lands where the model clicked");
            drop(aside);
            assert_eq!(front(), w, "and the program is in front again");
        }
        let stays = Aside::begin(w).unwrap().expect("the front was taken").linger();
        stays.rests(Some((w, (-2850, 180))));
        sleep(Duration::from_millis(400));
        assert!(front() != w && stays.alive(), "the model's mouse stays");
        assert_eq!({ LANDED.lock().unwrap().clear(); press() }, [pair(150, 80)], "and its clicks land");
        drop(stays);
        assert_eq!(front(), w, "until its work ends");
        assert_eq!(mouse(), was, "the user's mouse stays where it is");
    }

    /// A key that reaches the invisible window goes on to the program it stands in for.
    #[test]
    fn a_key_pressed_meanwhile_is_not_lost() {
        let _turn = crate::windows_of_a_test();
        static KEYS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn count(w: HWND, message: u32, a: WPARAM, l: LPARAM) -> LRESULT {
            if message == WM_KEYDOWN && a == VK_SPACE as usize { KEYS.fetch_add(1, Ordering::Relaxed); }
            unsafe { DefWindowProcW(w, message, a, l) }
        }
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let name: Vec<u16> = "tephra key test\0".encode_utf16().collect();
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(count);
            c.lpszClassName = name.as_ptr();
            RegisterClassW(&c);
            let w = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), WS_POPUP, -3000, 100, 40, 30, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            tell.send(w as usize).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { DispatchMessageW(&m); }
        });
        let w = told.recv().unwrap();
        FOLLOWS.store(w, Ordering::Relaxed);
        post(stand().unwrap(), WM_KEYDOWN, VK_SPACE as usize, 1).unwrap();
        for _ in 0..100 { if KEYS.load(Ordering::Relaxed) > 0 { break; } sleep(Duration::from_millis(10)); }
        assert_eq!(KEYS.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_small_picture_is_spread_out() {
        // 4 x 2 pixels, of which the left half of the upper line is the real picture.
        let from: Vec<u8> = [1, 2, 0, 0, 0, 0, 0, 0].iter().flat_map(|n| [*n; 4]).collect();
        let to: Vec<u8> = enlarge(&from, 4, 2, 0.5).chunks(4).map(|p| p[0]).collect();
        assert_eq!(to, [1, 1, 2, 2, 1, 1, 2, 2]);
    }

    #[test]
    fn each_way_has_a_name_and_a_next() {
        for w in [Way::Plain, Way::Held, Way::Real] { assert_eq!(Way::named(w.name()), Some(w)); }
        assert_eq!((Way::Plain.next(), Way::Held.next(), Way::Real.next()), (Some(Way::Held), Some(Way::Real), None));
    }
    #[test]
    fn a_plus_at_the_end_is_a_key() {
        let k = |s: &str| keys_in(s).join(" ");
        for (s, keys) in [("ctrl+s", "ctrl s"), ("Ctrl + Shift + S", "ctrl shift s"), ("enter", "enter"), ("+", "+"), ("plus", "+"), ("ctrl+-", "ctrl -"), ("ctrl+minus", "ctrl -"), ("", ""), ("ctrl+", "ctrl"), ("?", "?")] { assert_eq!(k(s), keys, "{s}"); }
        for s in ["ctrl+shift++", "ctrl++", "ctrl + shift + +", "ctrl+plus"] {
            let all = keys_in(s);
            // On a keyboard that has it without Shift it stays what it is.
            assert!(all.len() >= 2 && all[0] == "ctrl" && known(all.last().unwrap()) && !["ctrl", "shift"].contains(&all.last().unwrap().as_str()), "{s}: {all:?}");
        }
        assert!(keys_in("ctrl+shift+%").iter().all(|k| known(k)) && keys_in("ctrl+shift+%").len() == 3);
    }
    #[test]
    fn standalone_modifier_keys_and_win_guard() {
        assert_eq!(code("alt"), Some((VK_MENU, false)));
        assert_eq!(code("ctrl"), Some((VK_CONTROL, false)));
        assert_eq!(code("control"), Some((VK_CONTROL, false)));
        assert_eq!(code("shift"), Some((VK_SHIFT, false)));
        for w in ["win", "windows", "cmd", "meta"] {
            let err = press(0, &[w.to_string()], Duration::from_millis(10), &|| false).unwrap_err();
            assert!(err.contains("Windows key"), "{w}: {err}");
        }
    }
    #[test]
    fn restore_cursor_skips_if_user_moved() {
        assert!(should_restore((500, 300), (500, 300)));
        assert!(should_restore((512, 290), (500, 300)));
        assert!(!should_restore((530, 300), (500, 300)));
        assert!(!should_restore((500, 320), (500, 300)));
    }
}
