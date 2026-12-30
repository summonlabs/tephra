//! A glowing edge around the monitor the model works on, for as long as it works. Clicks go through it, and pictures do not show it.
use crate::{pointer, readout::show};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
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
        let next = (works && c.border).then(|| (monitor(window), c.color.clone())).filter(|(m, _)| m[2] > 100 && m[3] > 100);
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
