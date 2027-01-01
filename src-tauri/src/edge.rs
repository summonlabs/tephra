//! A glowing edge around the monitor the model works on, for as long as it works. Clicks go through it, and pictures do not show it.
//! Also which monitor the user chose for what the model opens. Its edge glows for a moment right after they said it.
use crate::{pointer, readout::show};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayDevicesW, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, DISPLAY_DEVICEW, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// When the model last did something with the PC, and in which window.
pub type Shared = Arc<Mutex<(Option<SystemTime>, usize)>>;
/// There while a model answers. Tephra's window writes and removes it.
pub fn file(folder: &Path) -> PathBuf { folder.with_file_name("works") }

fn monitor(window: usize) -> [i32; 4] {
    unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST), &mut m);
        let r = m.rcMonitor;
        [r.left, r.top, r.right - r.left, r.bottom - r.top]
    }
}
/// Top, bottom, left and right, as pictures of their own: one for the whole monitor would be thirty megabytes of nothing.
fn strips([left, top, wide, high]: [i32; 4], color: [u8; 3]) -> [((Vec<u8>, i32, i32), i32, i32); 4] {
    let deep = (wide.min(high) / 60).clamp(12, 40);
    let line = (deep / 7).max(2);
    let strip = |x: i32, y: i32, w: i32, h: i32| {
        let mut p = Vec::with_capacity((w * h * 4) as usize);
        for j in y..y + h { for i in x..x + w {
            let d = i.min(j).min(wide - 1 - i).min(high - 1 - j);
            let solid = if d < line { 0.95 } else { 0.55 * (1.0 - (d - line) as f64 / (deep - line) as f64).max(0.0).powi(2) };
            p.extend([color[2], color[1], color[0], 255].map(|v| (v as f64 * solid).round() as u8));
        } }
        ((p, w, h), left + x, top + y)
    };
    [strip(0, 0, wide, deep), strip(0, high - deep, wide, deep), strip(0, deep, deep, high - 2 * deep), strip(wide - deep, deep, deep, high - 2 * deep)]
}

/// How long the edge glows after the user chose a monitor.
const GLOW: Duration = Duration::from_millis(1200);
/// For every chat, and for one whose name is not known.
const ALWAYS: &str = "";
const NO_NAME: &str = "-";
/// No certain monitor, also if there is one for every chat.
const ANY: &str = "any";

/// What was chosen last here: when, and where the next window goes until the model works in one. Then the windows that were sent there.
#[derive(Default)]
struct Chosen { glow: Option<([i32; 4], Instant)>, next: Option<[i32; 4]>, sent: Vec<usize> }
static CHOSEN: Mutex<Chosen> = Mutex::new(Chosen { glow: None, next: None, sent: Vec::new() });
fn last() -> MutexGuard<'static, Chosen> { CHOSEN.lock().unwrap_or_else(|e| e.into_inner()) }
/// The model works in a window now, so the edge is around the monitor of that one.
pub fn here() { last().next = None; }
/// Waits until the glow is over, so that nothing opens before the user saw which monitor was meant.
pub fn glowed() {
    let left = last().glow.map_or(Duration::ZERO, |g| GLOW.saturating_sub(g.1.elapsed()));
    std::thread::sleep(left);
}
/// True the first time a window is sent to the chosen monitor. Where the user puts it after that, it stays.
pub fn first(window: usize) -> bool { let mut l = last(); let new = !l.sent.contains(&window); if new { l.sent.push(window); } new }

fn choices(folder: &Path) -> PathBuf { folder.with_file_name("monitors.json") }
/// What Windows calls the monitor itself. It stays the same when another one is unplugged or the order changes.
fn name([left, top, wide, high]: [i32; 4]) -> String {
    unsafe {
        let mut m: MONITORINFOEXW = std::mem::zeroed();
        m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: left + wide / 2, y: top + high / 2 }, MONITOR_DEFAULTTONEAREST), &mut m as *mut _ as *mut MONITORINFO);
        let mut d: DISPLAY_DEVICEW = std::mem::zeroed();
        d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        let words = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]);
        // With 1 it is the name of the device, which is its own also among two of the same make.
        if EnumDisplayDevicesW(m.szDevice.as_ptr(), 0, &mut d, 1) != 0 && d.DeviceID[0] != 0 { words(&d.DeviceID) } else { words(&m.szDevice) }
    }
}
/// Which monitor somebody means, by the words people use. The main one is the first. Nothing if no such monitor is there.
fn meant(words: &str, all: &[[i32; 4]]) -> Result<Option<usize>, String> {
    // The one that lies farthest to a side, if it does so clearly.
    let most = |far: &dyn Fn(&[i32; 4]) -> i32| {
        let mut by: Vec<(i32, usize)> = all.iter().enumerate().map(|(n, s)| (far(s), n)).collect();
        by.sort_by(|a, b| b.cmp(a));
        (by.len() > 1 && by[0].0 - by[1].0 > 200).then(|| by[0].1)
    };
    let only = |fits: &dyn Fn(&[i32; 4]) -> bool| { let mut f = all.iter().enumerate().filter(|(_, s)| fits(*s)); f.next().filter(|_| f.next().is_none()).map(|(n, _)| n) };
    let (across, down) = (|s: &[i32; 4]| s[0] + s[2] / 2, |s: &[i32; 4]| s[1] + s[3] / 2);
    let mut found: Vec<Option<usize>> = vec![];
    for w in words.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        found.push(match w {
            "main" | "primary" | "first" | "1" | "1st" => Some(0),
            "second" | "2" | "2nd" | "two" => Some(1),
            "third" | "3" | "3rd" | "three" => Some(2),
            "fourth" | "4" | "4th" | "four" => Some(3),
            "other" if all.len() < 3 => Some(1),
            "left" | "leftmost" => most(&|s| -across(s)),
            "right" | "rightmost" => most(&across),
            "top" | "upper" | "above" => most(&|s| -down(s)),
            "bottom" | "lower" | "below" => most(&down),
            "middle" | "center" | "centre" => (all.len() == 3).then(|| { let mut by: Vec<usize> = (0..3).collect(); by.sort_by_key(|n| across(&all[*n])); by[1] }),
            "upright" | "vertical" | "portrait" => only(&|s| s[3] > s[2]),
            _ => continue,
        });
    }
    found.dedup();
    match found[..] {
        [Some(n)] => Ok((n < all.len()).then_some(n)),
        // With a single monitor left, the one that was meant is off.
        [None] if all.len() == 1 => Ok(None),
        _ => Err(format!("It is not clear which monitor \"{words}\" is. {} Ask the user which one.", listed(all))),
    }
}
fn listed(all: &[[i32; 4]]) -> String {
    let rest: String = (1..all.len()).map(|n| format!(" Screen {} is {}.", n + 1, crate::windows::lies(all[0], all[n]))).collect();
    format!("Screen 1 is the main one.{rest}")
}
fn load(folder: &Path) -> serde_json::Map<String, Value> { std::fs::read(choices(folder)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

/// Keeps which monitor the user chose, for this chat or for all, and lets its edge glow. Returns what the model is told.
pub fn choose(folder: &Path, chat: &str, words: &str, always: bool, all: &[[i32; 4]]) -> Result<String, String> {
    let chat = if chat.is_empty() { NO_NAME } else { chat };
    let any = words.trim().eq_ignore_ascii_case(ANY);
    let at = if any { None } else { meant(words, all)? };
    let Some(screen) = at.and_then(|n| all.get(n)).filter(|_| !any) else {
        if !any { return Ok(format!("There is no such monitor now: it is switched off or unplugged. {} Use the main one, and tell the user. ", listed(all))); }
        let mut kept = load(folder);
        if always { kept.remove(ALWAYS); kept.remove(chat); } else { kept.insert(chat.into(), json!(ANY)); }
        std::fs::write(choices(folder), Value::from(kept).to_string()).map_err(|e| e.to_string())?;
        *last() = Chosen::default();
        return Ok("Windows open where Windows puts them again. ".into());
    };
    let mut kept = load(folder);
    if always { kept.remove(chat); }
    kept.insert(if always { ALWAYS } else { chat }.into(), json!(name(*screen)));
    // The names of chats begin with their time, so the oldest comes first.
    while kept.len() > 200 { let Some(old) = kept.keys().find(|k| ![ALWAYS, NO_NAME].contains(&k.as_str())).cloned() else { break }; kept.remove(&old); }
    std::fs::write(choices(folder), Value::from(kept).to_string()).map_err(|e| e.to_string())?;
    *last() = Chosen { glow: pointer::choice(folder).border.then(|| (*screen, Instant::now())), next: Some(*screen), sent: vec![] };
    Ok(format!("What you open goes to screen {} now, in {}. ", at.unwrap_or(0) + 1, if always { "every chat" } else { "this chat" }))
}
/// The monitor for what is opened in this chat, if one was chosen: which, and whether the chosen one is gone and this is the main one.
pub fn wanted(folder: &Path, chat: &str, all: &[[i32; 4]]) -> Option<(usize, bool)> {
    let kept = load(folder);
    let is = kept.get(if chat.is_empty() { NO_NAME } else { chat }).or_else(|| kept.get(ALWAYS))?.as_str().filter(|n| *n != ANY)?;
    Some(all.iter().position(|s| name(*s) == is).map_or((0, true), |n| (n, false)))
}

/// Draws until the helper ends.
pub fn serve(folder: PathBuf, used: Shared, over: Arc<AtomicBool>) {
    let mut windows: Vec<isize> = vec![];
    let mut shown: Option<([i32; 4], String)> = None;
    while !over.load(Ordering::Relaxed) {
        let (at, window) = *used.lock().unwrap_or_else(|e| e.into_inner());
        let since = std::fs::metadata(file(&folder)).and_then(|m| m.modified()).ok();
        // Every chat has a helper of its own. Only the one that did something since the work began shows it.
        let works = at.zip(since).is_some_and(|(at, since)| at >= since);
        let c = pointer::choice(&folder);
        let (glow, ahead) = { let l = last(); (l.glow.filter(|g| g.1.elapsed() < GLOW).map(|g| g.0), l.next) };
        let place = glow.or_else(|| works.then(|| ahead.unwrap_or_else(|| monitor(window))));
        let next = place.filter(|_| c.border).map(|m| (m, c.color.clone())).filter(|(m, _)| m[2] > 100 && m[3] > 100);
        if next != shown {
            if let Some((place, color)) = &next {
                while windows.len() < 4 { let w = show::window(); if w == 0 { return; } windows.push(w); }
                for (w, (picture, x, y)) in windows.iter().zip(strips(*place, pointer::color(color))) {
                    show::put(*w, &picture, x, y);
                    unsafe { ShowWindow(*w as _, SW_SHOWNOACTIVATE); SetWindowPos(*w as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
                }
            } else { for w in &windows { unsafe { ShowWindow(*w as _, SW_HIDE); } } }
            shown = next;
        }
        show::rest(Duration::from_millis(120));
    }
    for w in windows { unsafe { DestroyWindow(w as _); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: [i32; 4] = [0, 0, 3840, 2160];
    const UPRIGHT: [i32; 4] = [3840, -400, 1440, 2560];
    const LEFT: [i32; 4] = [-1920, 300, 1920, 1080];

    #[test]
    fn monitors_are_known_by_the_words_people_use() {
        let is = |w: &str, all: &[[i32; 4]]| meant(w, all).map(|n| n.map(|n| n + 1)).map_err(|_| ());
        let two = [MAIN, UPRIGHT];
        for (words, n) in [("my second monitor", 2), ("the right one", 2), ("left", 1), ("main", 1), ("the upright one", 2), ("other", 2), ("Screen 2", 2), ("the second one, on the right", 2), ("vertical", 2)] { assert_eq!(is(words, &two), Ok(Some(n)), "{words}"); }
        let three = [MAIN, UPRIGHT, LEFT];
        for (words, n) in [("second", 2), ("third", 3), ("left", 3), ("right", 2), ("middle", 1), ("upright", 2)] { assert_eq!(is(words, &three), Ok(Some(n)), "{words}"); }
        // Which of two is the user's to say.
        for words in ["other", "the nice one", "", "the second on the left"] { assert_eq!(is(words, &three), Err(()), "{words}"); }
        assert_eq!(is("left", &[MAIN, [0, -1080, 3840, 1080]]), Err(()), "one over the other");
        assert_eq!(is("top", &[MAIN, [0, -1080, 3840, 1080]]), Ok(Some(2)));
        // Switched off.
        for words in ["second", "left", "the upright one"] { assert_eq!(is(words, &[MAIN]), Ok(None), "{words}"); }
        assert_eq!((is("third", &two), is("main", &[MAIN])), (Ok(None), Ok(Some(1))));
    }
    #[test]
    fn a_choice_holds_for_its_chat_or_for_all() {
        let folder = std::env::temp_dir().join(format!("tephra-edge-{}", std::process::id())).join("v");
        std::fs::create_dir_all(&folder).unwrap();
        // The real monitors of this PC, as their names come from Windows.
        let all = crate::computer::screens();
        assert_eq!(wanted(&folder, "a", &all), None);
        assert!(choose(&folder, "a", "main", false, &all).unwrap().contains("screen 1 now, in this chat"));
        assert_eq!((wanted(&folder, "a", &all), wanted(&folder, "b", &all)), (Some((0, false)), None));
        let (glow, next) = { let l = last(); (l.glow.map(|g| g.0), l.next) };
        assert_eq!((glow, next), (Some(all[0]), Some(all[0])));
        assert!(first(7) && !first(7));
        here();
        assert!(last().next.is_none());
        choose(&folder, "b", "main", true, &all).unwrap();
        choose(&folder, "a", "any", false, &all).unwrap();
        assert_eq!((wanted(&folder, "a", &all), wanted(&folder, "b", &all), wanted(&folder, "", &all)), (None, Some((0, false)), Some((0, false))));
        // One that is not there is kept in mind, and the main one is used.
        std::fs::write(choices(&folder), json!({ "c": "gone" }).to_string()).unwrap();
        assert_eq!((wanted(&folder, "c", &all), wanted(&folder, "b", &all)), (Some((0, true)), None));
        assert!(choose(&folder, "c", "second", false, &all[..1]).unwrap().contains("switched off"));
        let names: std::collections::BTreeSet<String> = all.iter().map(|s| name(*s)).collect();
        assert_eq!(names.len(), all.len(), "each has a name of its own");
        // Without the glowing edge nothing glows.
        std::fs::write(pointer::file(&folder), json!({ "border": false }).to_string()).unwrap();
        choose(&folder, "a", "main", false, &all).unwrap();
        assert!(last().glow.is_none());
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}
