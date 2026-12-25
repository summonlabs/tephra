//! Basalt's numbers in a corner of the screen, over games too, like a frame counter. It asks Basalt itself, so it goes on
//! while Tephra's window is hidden. Clicks go through it, it never takes the focus, and it is left out of every picture of
//! the screen, so the model does not see it.
use crate::basalt;
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Mutex, atomic::{AtomicU64, Ordering}};
use std::time::{Duration, Instant};

#[derive(Deserialize, Clone, Default, PartialEq)]
pub struct Choice { on: bool, corner: String, screen: String, aside: bool }

static CHOICE: Mutex<Option<Choice>> = Mutex::new(None);
/// What the open chats are doing, in a word, as Basalt only knows about its own part.
static DOING: Mutex<String> = Mutex::new(String::new());
static NUMBERS: Mutex<Option<Numbers>> = Mutex::new(None);
/// Counts up when the readout is turned on or off, which ends the threads of the time before.
static RUN: AtomicU64 = AtomicU64::new(0);

#[tauri::command]
pub fn readout(choice: Choice) {
    let was = CHOICE.lock().unwrap().replace(choice.clone()).is_some_and(|c| c.on);
    if was == choice.on { return; }
    let run = RUN.fetch_add(1, Ordering::Relaxed) + 1;
    if choice.on {
        std::thread::spawn(move || ask(run));
        #[cfg(windows)]
        std::thread::spawn(move || show::serve(run));
    }
}

/// How large each screen is, in the order the choice counts them.
#[tauri::command]
pub fn readout_screens() -> Vec<[i32; 4]> { crate::computer::screens() }

#[tauri::command]
pub fn readout_doing(word: String) { *DOING.lock().unwrap() = word; }

#[derive(Clone, Default, PartialEq, Debug)]
struct Numbers { up: bool, slot: u64, state: String, speed: f64, cache: Option<f64>, used: u64, room: u64, prefill: f64, read: Option<u64> }

impl Numbers {
    /// Between requests Basalt gives no speeds, so the last ones stay.
    fn slots(&mut self, rows: &Value, prefill: &mut Option<(String, Instant, u64)>, now: Instant) {
        let Some(rows) = rows.as_array().filter(|r| !r.is_empty()) else { return };
        let busy = |r: &&Value| r["is_processing"] == true;
        let row = rows.iter().find(busy).or(rows.iter().find(|r| r["id"].as_u64() == Some(self.slot))).unwrap_or(&rows[0]);
        let n = |k: &str| row[k].as_u64().unwrap_or(0);
        self.up = true;
        self.slot = n("id");
        self.state = if busy(&row) { row["state"].as_str().unwrap_or_default().into() } else { "idle".into() };
        self.room = n("n_ctx");
        self.used = if busy(&row) { n("prompt_tokens") + n("generated") } else { n("ctx_used") };
        if let Some(s) = row["tok_s"].as_f64().filter(|s| *s > 0.0) { self.speed = s; }
        self.read = None;
        if self.state != "prefill" { *prefill = None; return; }
        let (total, done) = (n("prompt_tokens"), row["prefill_done"].as_u64());
        self.read = done.filter(|_| total > 0).map(|d| d * 100 / total);
        if let Some(d) = done {
            // Counted from the first figure seen, since what came before it was mostly reused.
            let id = row["started"].to_string();
            if prefill.as_ref().is_none_or(|p| p.0 != id) { *prefill = Some((id, now, d)); }
            let (_, from, first) = prefill.as_ref().unwrap();
            let secs = now.duration_since(*from).as_secs_f64();
            if d > *first && secs > 0.15 { self.prefill = (d - first) as f64 / secs; }
        }
    }
    fn metrics(&mut self, m: &Value) {
        let Some(last) = m["requests"].as_array().into_iter().flatten().max_by(|a, b| a["time"].as_f64().unwrap_or(0.0).total_cmp(&b["time"].as_f64().unwrap_or(0.0))) else { return };
        let n = |k: &str| last[k].as_f64().unwrap_or(0.0);
        if n("prompt_tokens") > 0.0 { self.cache = Some(n("reused") / n("prompt_tokens")); }
        if self.state == "prefill" { return; }
        if n("prompt_ms") > 0.0 && n("prompt_tokens") > n("reused") { self.prefill = (n("prompt_tokens") - n("reused")) / n("prompt_ms") * 1000.0; }
        if self.state == "idle" && n("decode_tok_s") > 0.0 { self.speed = n("decode_tok_s"); }
    }
    /// Each line: what stands out, and what it is.
    fn lines(&self, doing: &str) -> Vec<(String, String)> {
        if !self.up { return vec![("Basalt is off".into(), String::new())]; }
        let word = match (self.state.as_str(), doing) {
            ("prefill", _) => "Prefilling",
            (_, d) if !d.is_empty() => d,
            ("idle", _) => "Idle",
            _ => "Writing",
        };
        let dash = |x: f64, s: String| if x > 0.0 { s } else { "–".into() };
        vec![
            (word.into(), self.read.map(|r| format!("{r}%")).unwrap_or_default()),
            (dash(self.speed, format!("{:.0}", self.speed)), "tok/s".into()),
            (self.cache.map_or("–".into(), |c| format!("{:.0}%", if c < 1.0 { (c * 100.0).min(99.0) } else { 100.0 })), "cached".into()),
            (short(self.used as f64), format!("of {}", short(self.room as f64))),
            (dash(self.prefill, short(self.prefill)), "prefill".into()),
        ]
    }
}

fn short(n: f64) -> String {
    if n < 1000.0 { format!("{n:.0}") } else if n < 9950.0 { format!("{:.1}k", n / 1000.0) } else { format!("{:.0}k", n / 1000.0) }
}

fn ask(run: u64) {
    let (mut numbers, mut prefill, mut full) = (Numbers::default(), None, None::<Instant>);
    while RUN.load(Ordering::Relaxed) == run {
        match basalt::basalt_slots() {
            Ok(rows) => {
                numbers.slots(&rows, &mut prefill, Instant::now());
                if full.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
                    if let Ok(m) = basalt::basalt_metrics() { numbers.metrics(&m); }
                    full = Some(Instant::now());
                }
            }
            Err(_) => numbers.up = false,
        }
        *NUMBERS.lock().unwrap() = Some(numbers.clone());
        std::thread::sleep(Duration::from_millis(if numbers.up { 150 } else { 2000 }));
    }
}

#[cfg(windows)]
mod show {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{POINT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

    /// The text as a picture with see-through surroundings, four bytes a pixel, and its size. A dark rim keeps it readable
    /// on anything.
    pub fn draw(lines: &[(String, String)], height: i32, right: bool) -> (Vec<u8>, i32, i32) {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let font = |weight: u32| CreateFontW(-height, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, wide("Segoe UI").as_ptr());
            let fonts = [font(FW_BOLD), font(FW_SEMIBOLD)];
            let first = SelectObject(dc, fonts[0]);
            let size = |n: usize, s: &str| { let mut z = SIZE { cx: 0, cy: 0 }; SelectObject(dc, fonts[n]); let w = wide(s); GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32 - 1, &mut z); z };
            let (rim, gap, step) = ((height / 9).max(1), height / 4, size(0, "0").cy);
            let widths: Vec<_> = lines.iter().map(|(a, b)| { let (x, y) = (size(0, a).cx, size(1, b).cx); (x, if b.is_empty() { x } else { x + gap + y }) }).collect();
            let (w, h) = (widths.iter().map(|x| x.1).max().unwrap_or(0) + 2 * rim, step * lines.len() as i32 + 2 * rim);
            let mut form: BITMAPINFO = std::mem::zeroed();
            form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &form, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() { SelectObject(dc, first); for f in fonts { DeleteObject(f); } DeleteDC(dc); return (vec![], 0, 0); }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            for (n, ((a, b), (x, all))) in lines.iter().zip(&widths).enumerate() {
                let (left, top) = (if right { w - rim - all } else { rim }, rim + n as i32 * step);
                // How much of a pixel a letter covers: in red for what stands out, in green for the rest.
                for (f, s, at, color) in [(0, a, left, 0x0000FF), (1, b, left + x + gap, 0x00FF00)] {
                    let s = wide(s);
                    SelectObject(dc, fonts[f]); SetTextColor(dc, color);
                    TextOutW(dc, at, top, s.as_ptr(), s.len() as i32 - 1);
                }
            }
            GdiFlush();
            let cover = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            SelectObject(dc, old); SelectObject(dc, first); DeleteObject(bitmap); for f in fonts { DeleteObject(f); } DeleteDC(dc);
            let text = |x: i32, y: i32| if x < 0 || y < 0 || x >= w || y >= h { (0, 0) } else { let i = ((y * w + x) * 4) as usize; (cover[i + 2] as u32, cover[i + 1] as u32) };
            let round: Vec<(i32, i32)> = (-rim..=rim).flat_map(|y| (-rim..=rim).map(move |x| (x, y))).filter(|(x, y)| x * x + y * y <= rim * rim + 1).collect();
            let mut out = vec![0u8; cover.len()];
            for y in 0..h { for x in 0..w {
                let (loud, soft) = text(x, y);
                let dark = round.iter().map(|(i, j)| { let (a, b) = text(x + i, y + j); a.max(b) }).max().unwrap_or(0) * 225 / 255;
                let ink = (loud + soft).min(255);
                let i = ((y * w + x) * 4) as usize;
                // Already multiplied by how solid the pixel is, as Windows wants it. Blue, green, red.
                for (c, (l, s)) in [(38, 214), (170, 218), (255, 222)].into_iter().enumerate() { out[i + c] = ((loud * l + soft * s) / 255).min(ink) as u8; }
                out[i + 3] = (ink + dark * (255 - ink) / 255) as u8;
            } }
            (out, w, h)
        }
    }

    /// Makes the window without showing it. `WDA_EXCLUDEFROMCAPTURE` keeps it out of pictures of the screen.
    pub fn window() -> isize {
        unsafe {
            let w = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("Static").as_ptr(), null_mut(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), null_mut(), null_mut());
            if !w.is_null() && SetWindowDisplayAffinity(w, WDA_EXCLUDEFROMCAPTURE) == 0 { DestroyWindow(w); return 0; }
            w as isize
        }
    }

    pub fn put(window: isize, (pixels, w, h): &(Vec<u8>, i32, i32), x: i32, y: i32) {
        if pixels.is_empty() { return; }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut form: BITMAPINFO = std::mem::zeroed();
            form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: *w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &form, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bitmap.is_null() {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
                let old = SelectObject(dc, bitmap);
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                UpdateLayeredWindow(window as _, null_mut(), &POINT { x, y }, &SIZE { cx: *w, cy: *h }, dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA);
                SelectObject(dc, old); DeleteObject(bitmap);
            }
            DeleteDC(dc);
        }
    }

    /// The screens to show it on, each with the part a full-screen window or the desktop leaves free.
    fn places(screen: &str, aside: bool, last: &mut isize) -> Vec<[i32; 4]> {
        unsafe {
            let mut front = GetForegroundWindow();
            // Tephra shows the numbers itself, so the user can have them step aside for it. They then stay with the program
            // used before, unless Tephra covers that.
            let (mut owner, mut own) = (0, null_mut());
            GetWindowThreadProcessId(front, &mut owner);
            if aside && owner == std::process::id() {
                own = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
                front = *last as _;
            } else if !front.is_null() { *last = front as isize; }
            let used = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
            let mut r = std::mem::zeroed();
            GetWindowRect(front, &mut r);
            let all = crate::computer::screens();
            let chosen: Vec<_> = match screen.parse::<usize>() { Ok(n) => all.get(n.wrapping_sub(1)).copied().into_iter().collect(), Err(_) => all.clone() };
            // One that is unplugged is made up for by the one in use.
            let only_used = screen != "all" && (screen.parse::<usize>().is_err() || chosen.is_empty());
            (if chosen.is_empty() { all } else { chosen }).into_iter().filter_map(|[x, y, w, h]| {
                let m = MonitorFromPoint(POINT { x: x + w / 2, y: y + h / 2 }, MONITOR_DEFAULTTONEAREST);
                if m == own || (only_used && m != used) { return None; }
                let full = m == used && r.left <= x && r.top <= y && r.right >= x + w && r.bottom >= y + h;
                let mut info: MONITORINFO = std::mem::zeroed();
                info.cbSize = size_of::<MONITORINFO>() as u32;
                if full || GetMonitorInfoW(m, &mut info) == 0 { return Some([x, y, w, h]); }
                let k = info.rcWork;
                Some([k.left, k.top, k.right - k.left, k.bottom - k.top])
            }).collect()
        }
    }

    pub fn serve(run: u64) {
        let mut windows: Vec<(isize, String)> = vec![];
        let (mut tick, mut last) = (0u32, 0isize);
        while RUN.load(Ordering::Relaxed) == run {
            let choice = CHOICE.lock().unwrap().clone().unwrap_or_default();
            let numbers = NUMBERS.lock().unwrap().clone();
            if let Some(numbers) = numbers {
                let lines = numbers.lines(&DOING.lock().unwrap());
                let places = places(&choice.screen, choice.aside, &mut last);
                let (right, low) = (choice.corner.ends_with("right"), choice.corner.starts_with("bottom"));
                while windows.len() < places.len() { match window() { 0 => return, w => windows.push((w, String::new())) } }
                for (n, (w, was)) in windows.iter_mut().enumerate() {
                    let Some([x, y, wide, high]) = places.get(n).copied() else {
                        if !was.is_empty() { unsafe { ShowWindow(*w as _, SW_HIDE); } was.clear(); }
                        continue;
                    };
                    let now = format!("{lines:?}{:?}{}", places[n], choice.corner);
                    if now != *was {
                        let height = (high / 90).max(15);
                        let picture = draw(&lines, height, right);
                        let edge = height / 2;
                        put(*w, &picture, if right { x + wide - picture.1 - edge } else { x + edge }, if low { y + high - picture.2 - edge } else { y + edge });
                        if was.is_empty() { unsafe { ShowWindow(*w as _, SW_SHOWNOACTIVATE); } }
                        *was = now;
                    }
                    // A game that came to the front may have put itself above.
                    if tick % 10 == 0 { unsafe { SetWindowPos(*w as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
                }
            }
            tick = tick.wrapping_add(1);
            unsafe { let mut m = std::mem::zeroed(); while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 { DispatchMessageW(&m); } }
            std::thread::sleep(Duration::from_millis(100));
        }
        for (w, _) in windows { unsafe { DestroyWindow(w as _); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn says_what_basalt_is_doing() {
        let (mut n, mut p, t) = (Numbers::default(), None, Instant::now());
        assert_eq!(n.lines("Thinking")[0].0, "Basalt is off");
        let row = |state: &str, done: u64, made: u64| json!([{ "id": 0, "n_ctx": 131072, "is_processing": state != "idle", "state": state, "tok_s": if made > 0 { 124.4 } else { 0.0 }, "generated": made, "prompt_tokens": 68000, "prefill_done": done, "started": 5.0, "ctx_used": 68446 }]);
        n.slots(&row("prefill", 34000, 0), &mut p, t);
        n.slots(&row("prefill", 51000, 0), &mut p, t + Duration::from_secs(5));
        assert_eq!(n.lines("Thinking")[0], ("Prefilling".into(), "75%".into()));
        assert_eq!(n.lines("")[4], ("3.4k".into(), "prefill".into()));
        n.slots(&row("decode", 68000, 300), &mut p, t);
        assert_eq!(n.lines("Thinking")[..2], [("Thinking".into(), String::new()), ("124".into(), "tok/s".into())]);
        n.slots(&row("idle", 0, 0), &mut p, t);
        n.metrics(&json!({ "requests": [{ "time": 2.0, "prompt_tokens": 1000, "reused": 999, "prompt_ms": 10.0 }, { "time": 1.0, "prompt_tokens": 9, "reused": 0 }] }));
        assert_eq!(n.lines(""), [("Idle", ""), ("124", "tok/s"), ("99%", "cached"), ("68k", "of 131k"), ("100", "prefill")].map(|(a, b)| (a.to_string(), b.to_string())));
    }
}
