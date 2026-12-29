//! Basalt's numbers in a corner of the screen, over games too, like a frame counter, and if wanted the chat beside them. It asks Basalt itself, so it goes on
//! while Tephra's window is hidden. Clicks go through it, it never takes the focus, and it is left out of every picture of
//! the screen, so the model does not see it.
use crate::basalt;
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Mutex, atomic::{AtomicU64, Ordering}};
use std::time::{Duration, Instant};

#[derive(Deserialize, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Choice {
    on: bool, corner: String, screen: String, aside: bool,
    /// Which numbers, in their order, and how many stand side by side.
    order: Vec<String>, off: Vec<String>, columns: usize,
    /// Decimal places for cache, prefill progress, and draft acceptance percentages (0, 1, or 2).
    precision: u8,
    /// The chat: whether it shows, on which side of the numbers ("above", "below", "left" or "right"; left empty, away from the
    /// corner), and its size on a screen 1080 pixels high.
    feed: bool, place: String, wide: u32, high: u32,
    /// Its letters and how dark it is behind them, in percent.
    size: u32, shade: u32,
    /// Whether recordings show it. Every picture of the screen does then, so the model sees it as well.
    recorded: bool,
}

static CHOICE: Mutex<Option<Choice>> = Mutex::new(None);
/// What the open chats are doing, in a word, as Basalt only knows about its own part.
static DOING: Mutex<(String, Option<Instant>)> = Mutex::new((String::new(), None));
/// The end of the chat: who or what each piece is from, and its words.
static FEED: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);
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
pub fn readout_doing(word: String, seconds: Option<f64>) {
    let since = seconds.and_then(|s| Duration::try_from_secs_f64(s).ok()).and_then(|s| Instant::now().checked_sub(s));
    *DOING.lock().unwrap() = (word, since);
}

/// Minutes and seconds, as on a stopwatch.
fn clock(s: u64) -> String { if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } }

#[tauri::command]
pub fn readout_feed(lines: Vec<(String, String)>) { *FEED.lock().unwrap() = lines; }

/// Where the numbers and the chat go, each as left, top, width and height. Together they stand in a corner or halfway down a side,
/// the chat on whichever side of the numbers is chosen, and never off the screen.
fn layout(numbers: (i32, i32), [x, y, w, h]: [i32; 4], edge: i32, c: &Choice) -> ([i32; 4], [i32; 4]) {
    let (right, low, middle) = (c.corner.ends_with("right"), c.corner.starts_with("bottom"), c.corner.starts_with("middle"));
    let place = if c.place.is_empty() { if low { "above" } else { "below" } } else { &c.place };
    let side = place == "left" || place == "right";
    let own = |n: u32| (n.min(8000) as i64 * h as i64 / 1080) as i32;
    let (nw, nh) = numbers;
    let gap = if c.feed && nw > 0 && nh > 0 { edge } else { 0 };
    // What the numbers leave of the screen.
    let (dx, dy) = if side { (nw + gap, 0) } else { (0, nh + gap) };
    let (fw, fh) = if c.feed { (own(c.wide).min(w - 2 * edge - dx).max(0), own(c.high).min(h - 2 * edge - dy).max(0)) } else { (0, 0) };
    let (both_w, both_h) = if side { (nw + gap + fw, nh.max(fh)) } else { (nw.max(fw), nh + gap + fh) };
    let along = |start: i32, all: i32, takes: i32, end: bool, half: bool| if half { start + (all - takes) / 2 } else if end { start + all - takes } else { start };
    let left = along(x + edge, w - 2 * edge, both_w, right, false);
    let top = along(y + edge, h - 2 * edge, both_h, low, middle);
    // Within what both take, each keeps to the side of the screen they stand at.
    let across = |takes: i32| along(left, both_w, takes, right, false);
    let down = |takes: i32| along(top, both_h, takes, low, middle);
    let (n, f) = match place {
        "above" => ((across(nw), top + fh + gap), (across(fw), top)),
        "left" => ((left + fw + gap, down(nh)), (left, down(fh))),
        "right" => ((left, down(nh)), (left + nw + gap, down(fh))),
        _ => ((across(nw), top), (across(fw), top + nh + gap)),
    };
    ([n.0, n.1, nw, nh], [f.0, f.1, fw, fh])
}

/// Minimum uncached prompt tokens before updating idle prefill tok/s (avoids KV-overhead distortion on 99%+ cached turns).
const MIN_PREFILL_TOKENS: f64 = 128.0;

#[derive(Clone, Default, PartialEq, Debug)]
struct Numbers {
    up: bool, slot: u64, state: String, speed: f64, cache: Option<f64>, used: u64, room: u64,
    prefill: f64, read: Option<f64>, gpu: Option<f64>,
    prefill_started: Option<(String, Instant)>, after_prefill: Option<Instant>,
    read_ms: Option<f64>, drafts: Option<f64>,
}

impl Numbers {
    /// Between requests Basalt gives no speeds, so the last ones stay.
    fn slots(&mut self, rows: &Value, prefill: &mut Option<(String, Instant, u64)>, now: Instant) {
        let Some(rows) = rows.as_array().filter(|r| !r.is_empty()) else { return };
        let was_prefill = self.state == "prefill";
        let busy = |r: &&Value| r["is_processing"] == true;
        let row = rows.iter().find(busy).or(rows.iter().find(|r| r["id"].as_u64() == Some(self.slot))).unwrap_or(&rows[0]);
        let n = |k: &str| row[k].as_u64().unwrap_or(0);
        self.up = true;
        self.slot = n("id");
        self.state = if busy(&row) { row["state"].as_str().unwrap_or_default().into() } else { "idle".into() };
        self.room = n("n_ctx");
        self.used = if busy(&row) { n("prompt_tokens") + n("generated") } else { n("ctx_used") };
        if let Some(s) = row["tok_s"].as_f64().filter(|s| *s > 0.0) { self.speed = s; }
        if busy(&row) && n("drafts_offered") > 0 {
            self.drafts = Some(n("drafts_accepted") as f64 / n("drafts_offered") as f64);
        }
        self.read = None;
        if self.state != "prefill" {
            *prefill = None;
            self.prefill_started = None;
            if was_prefill && busy(&row) { self.after_prefill = Some(now); }
            else if !busy(&row) { self.after_prefill = None; }
            return;
        }
        self.after_prefill = None;
        let id = row["started"].to_string();
        if self.prefill_started.as_ref().is_none_or(|p| p.0 != id) { self.prefill_started = Some((id.clone(), now)); }
        self.read_ms = self.prefill_started.as_ref().map(|(_, t)| now.duration_since(*t).as_secs_f64() * 1000.0);
        let (total, done) = (n("prompt_tokens"), row["prefill_done"].as_u64());
        self.read = done.filter(|_| total > 0).map(|d| (d as f64 / total as f64).min(1.0));
        if let Some(d) = done {
            // Counted from the first figure seen, since what came before it was mostly reused.
            if prefill.as_ref().is_none_or(|p| p.0 != id) { *prefill = Some((id, now, d)); }
            let (_, from, first) = prefill.as_ref().unwrap();
            let secs = now.duration_since(*from).as_secs_f64();
            if d > *first && secs > 0.15 { self.prefill = (d - first) as f64 / secs; }
        }
    }
    fn metrics(&mut self, m: &Value) {
        self.gpu = m["hardware"]["gpus"][0]["mem_used"].as_f64();
        let mut reqs: Vec<&Value> = m["requests"].as_array().into_iter().flatten().collect();
        reqs.sort_by(|a, b| b["time"].as_f64().unwrap_or(0.0).total_cmp(&a["time"].as_f64().unwrap_or(0.0)));
        let Some(last) = reqs.first().copied() else { return };
        let n = |r: &Value, k: &str| r[k].as_f64().unwrap_or(0.0);
        if n(last, "prompt_tokens") > 0.0 { self.cache = Some(n(last, "reused") / n(last, "prompt_tokens")); }
        if (self.state == "idle" || self.drafts.is_none()) && n(last, "drafts_offered") > 0.0 {
            self.drafts = Some(n(last, "drafts_accepted") / n(last, "drafts_offered"));
        }
        if self.state == "prefill" { return; }
        if n(last, "prompt_ms") > 0.0 { self.read_ms = Some(n(last, "prompt_ms")); }
        else if n(last, "ttft_s") > 0.0 { self.read_ms = Some(n(last, "ttft_s") * 1000.0); }
        let big = reqs.iter().copied().find(|r| n(r, "prompt_ms") > 0.0 && n(r, "prompt_tokens") - n(r, "reused") >= MIN_PREFILL_TOKENS);
        if let Some(b) = big {
            self.prefill = (n(b, "prompt_tokens") - n(b, "reused")) / n(b, "prompt_ms") * 1000.0;
        } else if self.prefill == 0.0 && n(last, "prompt_ms") > 0.0 && n(last, "prompt_tokens") > n(last, "reused") {
            self.prefill = (n(last, "prompt_tokens") - n(last, "reused")) / n(last, "prompt_ms") * 1000.0;
        }
        if self.state == "idle" && n(last, "decode_tok_s") > 0.0 { self.speed = n(last, "decode_tok_s"); }
    }
    /// The chosen numbers, in rows of so many.
    fn rows(&self, doing: &str, since: Option<Instant>, now: Instant, c: &Choice) -> Vec<Vec<(String, String)>> {
        let mut all = self.lines(doing, c.precision);
        let phase_start = if !self.up {
            None
        } else if self.state == "prefill" {
            self.prefill_started.as_ref().map(|(_, t)| *t)
        } else if !doing.is_empty() {
            if self.state != "idle" {
                match (since, self.after_prefill) { (Some(a), Some(b)) => Some(a.max(b)), (a, b) => a.or(b) }
            } else {
                since
            }
        } else {
            None
        };
        // How long the current phase has gone on, so that a step that hangs is seen to hang.
        if let Some(t) = phase_start {
            all[0].2 = format!("{} {}", all[0].2, clock(now.saturating_duration_since(t).as_secs())).trim().into();
        }
        if !self.up { return vec![vec![(all[0].1.clone(), all[0].2.clone())]]; }
        let chosen: Vec<_> = c.order.iter().filter(|k| !c.off.contains(k)).filter_map(|k| all.iter().find(|l| l.0 == k)).map(|l| (l.1.clone(), l.2.clone())).collect();
        chosen.chunks(c.columns.clamp(1, 6)).map(<[_]>::to_vec).collect()
    }
    /// Each number: its name in the settings, what stands out, and what it is.
    fn lines(&self, doing: &str, precision: u8) -> Vec<(&'static str, String, String)> {
        if !self.up { return vec![("doing", "Basalt is off".into(), String::new())]; }
        let word = match (self.state.as_str(), doing) {
            ("prefill", _) => "Prefilling",
            (_, d) if !d.is_empty() => d,
            ("idle", _) => "Idle",
            _ => "Writing",
        };
        let dash = |x: f64, s: String| if x > 0.0 { s } else { "–".into() };
        let mut all = vec![
            ("doing", word.into(), self.read.map(|r| fmt_pct(r, precision)).unwrap_or_default()),
            ("speed", dash(self.speed, format!("{:.0}", self.speed)), "tok/s".into()),
            ("cache", self.cache.map_or("–".into(), |c| fmt_pct(c, precision)), "cached".into()),
            ("context", short(self.used as f64), format!("of {}", short(self.room as f64))),
            ("prefill", dash(self.prefill, short(self.prefill)), "prefill".into()),
            ("read_time", self.read_ms.map_or("–".into(), fmt_ms), "prefill time".into()),
            ("drafts", self.drafts.map_or("–".into(), |d| fmt_pct(d, precision)), "drafts".into()),
        ];
        if let Some(g) = self.gpu { all.push(("gpu", format!("{:.1}", g / (1u64 << 30) as f64), "GB".into())); }
        all
    }
}

/// Floors percentages below 100% so partial cache hits never round up to a misleading 100%.
fn fmt_pct(ratio: f64, decimals: u8) -> String {
    let r = ratio.clamp(0.0, 1.0);
    if r >= 1.0 { return "100%".into(); }
    let d = decimals.min(2) as usize;
    let scale = 10f64.powi(d as i32);
    let v = ((r * 100.0 * scale).floor() / scale).min(100.0 - 1.0 / scale);
    format!("{v:.d$}%")
}
fn fmt_ms(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") }
    else if ms < 60_000.0 { format!("{:.1}s", ms / 1000.0) }
    else { clock((ms / 1000.0).round() as u64) }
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
pub(crate) mod show {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{POINT, RECT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

    /// The text as a picture with see-through surroundings, four bytes a pixel, and its size. A dark rim keeps it readable
    /// on anything.
    pub fn draw(rows: &[Vec<(String, String)>], height: i32, right: bool) -> (Vec<u8>, i32, i32) {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let font = |weight: u32| CreateFontW(-height, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, wide("Segoe UI").as_ptr());
            let fonts = [font(FW_BOLD), font(FW_SEMIBOLD)];
            let first = SelectObject(dc, fonts[0]);
            let size = |n: usize, s: &str| { let mut z = SIZE { cx: 0, cy: 0 }; SelectObject(dc, fonts[n]); let w = wide(s); GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32 - 1, &mut z); z };
            let (rim, gap, step) = ((height / 9).max(1), height / 4, size(0, "0").cy);
            let widths: Vec<Vec<_>> = rows.iter().map(|r| r.iter().map(|(a, b)| { let (x, y) = (size(0, a).cx, size(1, b).cx); (x, if b.is_empty() { x } else { x + gap + y }) }).collect()).collect();
            // Numbers that stand under each other share a column as wide as the widest.
            let columns: Vec<i32> = (0..rows.iter().map(Vec::len).max().unwrap_or(0)).map(|c| widths.iter().filter_map(|r| r.get(c)).map(|x| x.1).max().unwrap_or(0)).collect();
            let start = |c: usize| rim + columns[..c].iter().map(|x| x + height).sum::<i32>();
            let (w, h) = (start(columns.len()) + rim - if columns.is_empty() { 0 } else { height }, step * rows.len() as i32 + 2 * rim);
            let mut form: BITMAPINFO = std::mem::zeroed();
            form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &form, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() { SelectObject(dc, first); for f in fonts { DeleteObject(f); } DeleteDC(dc); return (vec![], 0, 0); }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            for (n, c, (a, b), (x, all)) in rows.iter().zip(&widths).enumerate().flat_map(|(n, (r, s))| r.iter().zip(s).enumerate().map(move |(c, (l, s))| (n, c, l, s))) {
                let (left, top) = (start(c) + if right { columns[c] - all } else { 0 }, rim + n as i32 * step);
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

    /// The end of the chat on a see-through ground, the newest at the bottom. What does not fit goes off at the top.
    pub fn feed(lines: &[(String, String)], w: i32, h: i32, height: i32, shade: u32) -> (Vec<u8>, i32, i32) {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let font = |weight: u32| CreateFontW(-height, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, wide("Segoe UI").as_ptr());
            let fonts = [font(FW_SEMIBOLD), font(FW_BOLD)];
            let mut form: BITMAPINFO = std::mem::zeroed();
            form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &form, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() { for f in fonts { DeleteObject(f); } DeleteDC(dc); return (vec![], 0, 0); }
            let (old, first) = (SelectObject(dc, bitmap), SelectObject(dc, fonts[0]));
            SetBkMode(dc, TRANSPARENT as i32);
            let pad = height / 2;
            IntersectClipRect(dc, pad, pad, w - pad, h - pad);
            let mut low = h - pad;
            for (who, words) in lines.iter().rev() {
                if low <= pad { break; }
                // How much of a pixel a letter covers: in red for the user, in green for the model, in blue for what it does.
                let (f, color) = match who.as_str() { "user" => (1, 0x0000FF), "did" => (0, 0xFF0000), _ => (0, 0x00FF00) };
                SelectObject(dc, fonts[f]); SetTextColor(dc, color);
                let s = wide(words);
                let how = DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX;
                let mut r = RECT { left: pad, top: 0, right: w - pad, bottom: 0 };
                DrawTextW(dc, s.as_ptr(), s.len() as i32 - 1, &mut r, how | DT_CALCRECT);
                let tall = r.bottom;
                let mut r = RECT { left: pad, top: low - tall, right: w - pad, bottom: low };
                DrawTextW(dc, s.as_ptr(), s.len() as i32 - 1, &mut r, how);
                low -= tall + height / 3;
            }
            GdiFlush();
            let cover = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            SelectObject(dc, old); SelectObject(dc, first); DeleteObject(bitmap); for f in fonts { DeleteObject(f); } DeleteDC(dc);
            let ground = shade * 255 / 100;
            let ink = |i: usize| (cover[i] as u32 + cover[i + 1] as u32 + cover[i + 2] as u32).min(255);
            let mut out = vec![0u8; cover.len()];
            for y in 0..h as usize { for x in 0..w as usize {
                let i = (y * w as usize + x) * 4;
                let solid = ink(i);
                // A thin shadow keeps the words readable where the ground is clear.
                let near = if solid == 255 { 0 } else {
                    let row = w as usize * 4;
                    [(x > 0, i.wrapping_sub(4)), (x + 1 < w as usize, i + 4), (y > 0, i.wrapping_sub(row)), (y + 1 < h as usize, i + row)].iter().filter(|p| p.0).map(|p| ink(p.1)).max().unwrap_or(0) * 200 / 255
                };
                let dark = ground.max(near);
                let (did, said, user) = (cover[i] as u32, cover[i + 1] as u32, cover[i + 2] as u32);
                for (c, (u, s, d)) in [(38, 214, 158), (170, 218, 190), (255, 222, 205)].into_iter().enumerate() { out[i + c] = ((user * u + said * s + did * d) / 255).min(solid) as u8; }
                out[i + 3] = (solid + dark * (255 - solid) / 255) as u8;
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
            } else if crate::windows::system(&crate::quiet::class(front as usize)) || crate::quiet::class(front as usize) == crate::quiet::ASIDE {
                // The desktop covers the whole screen, and would pass for a game that does. The other one is there for a moment
                // while the model clicks.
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

    /// What stands on one screen: each window with what it shows now, how large the numbers are and the widest they were.
    struct Spot { numbers: (isize, String), feed: (isize, String), size: (i32, i32), broad: i32, fresh: bool, drawn: String }
    fn hide((w, was): &mut (isize, String)) { if !was.is_empty() { unsafe { ShowWindow(*w as _, SW_HIDE); } was.clear(); } }
    fn show((w, was): &mut (isize, String), now: String, picture: &(Vec<u8>, i32, i32), x: i32, y: i32) {
        put(*w, picture, x, y);
        if was.is_empty() { unsafe { ShowWindow(*w as _, SW_SHOWNOACTIVATE); } }
        *was = now;
    }

    /// Waits, but answers at once what other programs ask these windows. The controller for the PC asks every window on the
    /// screen many times before it is ready. Answers that took a tenth of a second each made it give up.
    pub fn rest(time: Duration) {
        let end = Instant::now() + time;
        loop {
            unsafe {
                let mut m = std::mem::zeroed();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 { DispatchMessageW(&m); }
                let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
                if left == 0 { return; }
                MsgWaitForMultipleObjects(0, std::ptr::null(), 0, left, QS_ALLINPUT);
            }
        }
    }

    pub fn serve(run: u64) {
        let (mut spots, mut before): (Vec<Spot>, Choice) = (vec![], Choice::default());
        let (mut tick, mut last) = (0u32, 0isize);
        while RUN.load(Ordering::Relaxed) == run {
            let choice = CHOICE.lock().unwrap().clone().unwrap_or_default();
            let numbers = NUMBERS.lock().unwrap().clone();
            if let Some(numbers) = numbers {
                let (word, since) = DOING.lock().unwrap().clone();
                let rows = numbers.rows(&word, since, Instant::now(), &choice);
                let said = if choice.feed { FEED.lock().unwrap().clone() } else { vec![] };
                let places = places(&choice.screen, choice.aside, &mut last);
                let right = choice.corner.ends_with("right");
                let anew = before != choice;
                if anew { before = choice.clone(); }
                while spots.len() < places.len() {
                    let (a, b) = (window(), window());
                    if a == 0 || b == 0 { return; }
                    spots.push(Spot { numbers: (a, String::new()), feed: (b, String::new()), size: (0, 0), broad: 0, fresh: true, drawn: String::new() });
                }
                for (n, spot) in spots.iter_mut().enumerate() {
                    if anew || spot.fresh {
                        (spot.broad, spot.fresh) = (0, false);
                        spot.drawn.clear();
                        let how = if choice.recorded { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE };
                        for w in [spot.numbers.0, spot.feed.0] { if unsafe { SetWindowDisplayAffinity(w as _, how) } == 0 { return; } }
                    }
                    let Some(area) = places.get(n).copied() else { hide(&mut spot.numbers); hide(&mut spot.feed); continue };
                    let (height, edge) = ((area[3] / 90).max(15), (area[3] / 90).max(15) / 2);
                    let now = format!("{rows:?}{area:?}");
                    let new = if rows.is_empty() { hide(&mut spot.numbers); spot.size = (0, 0); None }
                    else if now != spot.drawn { let p = draw(&rows, height, right); spot.size = (p.1, p.2); Some(p) }
                    else { None };
                    // The numbers get wider and narrower all the time. The chat beside them stays where the widest left it.
                    spot.broad = if rows.is_empty() { 0 } else { spot.broad.max(spot.size.0) };
                    let ([nx, ny, ..], [fx, fy, fw, fh]) = layout((spot.broad, spot.size.1), area, edge, &choice);
                    if let Some(picture) = new {
                        spot.drawn = now.clone();
                        show(&mut spot.numbers, now, &picture, if right { nx + spot.broad - picture.1 } else { nx }, ny);
                    }
                    let now = format!("{said:?}{:?}{}{}", [fx, fy, fw, fh], choice.size, choice.shade);
                    if said.is_empty() || fw < 40 || fh < 20 { hide(&mut spot.feed); }
                    else if now != spot.feed.1 {
                        let letters = (height as i64 * choice.size.clamp(50, 200) as i64 / 100) as i32;
                        show(&mut spot.feed, now, &feed(&said, fw, fh, letters, choice.shade.min(100)), fx, fy);
                    }
                    // A game that came to the front may have put itself above.
                    if tick % 10 == 0 { for w in [spot.numbers.0, spot.feed.0] { unsafe { SetWindowPos(w as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } } }
                }
            }
            tick = tick.wrapping_add(1);
            rest(Duration::from_millis(100));
        }
        for s in spots { unsafe { DestroyWindow(s.numbers.0 as _); DestroyWindow(s.feed.0 as _); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn says_what_basalt_is_doing() {
        let (mut n, mut p, t) = (Numbers::default(), None, Instant::now());
        assert_eq!(n.lines("Thinking", 0)[0].1, "Basalt is off");
        let said = |n: &Numbers, d: &str| n.lines(d, 0).into_iter().map(|l| (l.1, l.2)).collect::<Vec<_>>();
        let row = |state: &str, done: u64, made: u64| json!([{ "id": 0, "n_ctx": 131072, "is_processing": state != "idle", "state": state, "tok_s": if made > 0 { 124.4 } else { 0.0 }, "generated": made, "prompt_tokens": 68000, "prefill_done": done, "started": 5.0, "ctx_used": 68446 }]);
        n.slots(&row("prefill", 34000, 0), &mut p, t);
        n.slots(&row("prefill", 51000, 0), &mut p, t + Duration::from_secs(5));
        assert_eq!(said(&n, "Thinking")[0], ("Prefilling".into(), "75%".into()));
        assert_eq!(said(&n, "")[4], ("3.4k".into(), "prefill".into()));
        n.slots(&row("decode", 68000, 300), &mut p, t);
        assert_eq!(said(&n, "Thinking")[..2], [("Thinking".into(), String::new()), ("124".into(), "tok/s".into())]);
        n.slots(&row("idle", 0, 0), &mut p, t);
        n.metrics(&json!({ "requests": [{ "time": 2.0, "prompt_tokens": 1000, "reused": 999, "prompt_ms": 10.0 }, { "time": 1.0, "prompt_tokens": 9, "reused": 0 }] }));
        assert_eq!(said(&n, "")[..5], [("Idle", ""), ("124", "tok/s"), ("99%", "cached"), ("68k", "of 131k"), ("3.4k", "prefill")].map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn numbers_come_as_chosen() {
        let mut n = Numbers { up: true, state: "idle".into(), speed: 48.0, ..Default::default() };
        let c = |order: &[&str], off: &[&str], columns| Choice { order: order.iter().map(|s| s.to_string()).collect(), off: off.iter().map(|s| s.to_string()).collect(), columns, ..Default::default() };
        let now = Instant::now();
        let first = |n: &Numbers, c: &Choice| n.rows("", None, now, c).iter().map(|r| r.iter().map(|x| x.0.clone()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
        // GPU memory shows once Basalt has told it.
        assert_eq!(first(&n, &c(&["gpu", "speed", "doing"], &[], 2)), ["48 Idle"]);
        n.metrics(&json!({ "requests": [], "hardware": { "gpus": [{ "mem_used": 32212254720u64 }] } }));
        assert_eq!(first(&n, &c(&["gpu", "speed", "doing"], &[], 2)), ["30.0 48", "Idle"]);
        assert_eq!(first(&n, &c(&["gpu", "speed", "doing"], &["speed"], 1)), ["30.0", "Idle"]);
        assert!(first(&n, &c(&["gpu"], &["gpu"], 1)).is_empty());
    }

    #[test]
    fn a_running_clock_follows_the_word() {
        let now = Instant::now();
        let n = Numbers { up: true, state: "decode".into(), ..Default::default() };
        let c = Choice { order: vec!["doing".into()], columns: 1, ..Default::default() };
        assert_eq!(n.rows("Using the screen", Some(now - Duration::from_secs(83)), now, &c), [[("Using the screen".to_string(), "1:23".to_string())]]);
        assert_eq!(Numbers { state: "prefill".into(), read: Some(0.42), prefill_started: Some(("1".into(), now - Duration::from_secs(5))), ..n }.rows("Thinking", Some(now), now, &c), [[("Prefilling".to_string(), "42% 0:05".to_string())]]);
        assert_eq!(clock(3725), "1:02:05");
    }

    #[test]
    fn precision_floors_below_hundred() {
        assert_eq!(fmt_pct(50453.0 / 50477.0, 0), "99%");
        assert_eq!(fmt_pct(50453.0 / 50477.0, 1), "99.9%");
        assert_eq!(fmt_pct(50453.0 / 50477.0, 2), "99.95%");
        assert_eq!(fmt_pct(50476.0 / 50477.0, 0), "99%");
        assert_eq!(fmt_pct(50476.0 / 50477.0, 1), "99.9%");
        assert_eq!(fmt_pct(50476.0 / 50477.0, 2), "99.99%");
        assert_eq!(fmt_pct(1.0, 2), "100%");
        assert_eq!(fmt_pct(0.42359, 0), "42%");
        assert_eq!(fmt_pct(0.42359, 1), "42.3%");
        assert_eq!(fmt_pct(0.42359, 2), "42.35%");
    }

    #[test]
    fn prefill_speed_skips_tiny_cached_requests() {
        let mut n = Numbers { up: true, state: "idle".into(), ..Default::default() };
        n.metrics(&json!({
            "requests": [
                { "id": "r_2710", "time": 20.0, "prompt_tokens": 50477, "reused": 50453, "prompt_ms": 80.5, "decode_tok_s": 111.3, "drafts_offered": 526, "drafts_accepted": 57 },
                { "id": "r_2709", "time": 10.0, "prompt_tokens": 50315, "reused": 48291, "prompt_ms": 499.4, "decode_tok_s": 148.7, "drafts_offered": 613, "drafts_accepted": 97 }
            ]
        }));
        let lines = n.lines("", 2);
        let find = |k: &str| lines.iter().find(|l| l.0 == k).unwrap().clone();
        assert_eq!(find("cache").1, "99.95%");
        assert_eq!(find("prefill").1, "4.1k");
        assert_eq!(find("read_time").1, "80 ms");
        assert_eq!(find("drafts").1, "10.83%");
    }

    #[test]
    fn per_phase_clock_tracks_prefill_and_decode() {
        let (mut n, mut p, t0) = (Numbers::default(), None, Instant::now());
        let c = Choice { order: vec!["doing".into()], columns: 1, precision: 1, ..Default::default() };
        let row = |state: &str, done: u64| json!([{ "id": 0, "n_ctx": 131072, "is_processing": true, "state": state, "tok_s": 100.0, "generated": 10, "prompt_tokens": 1000, "prefill_done": done, "started": 9.0, "ctx_used": 1000 }]);
        n.slots(&row("prefill", 500), &mut p, t0);
        assert_eq!(n.rows("Thinking", Some(t0), t0 + Duration::from_secs(4), &c), [[("Prefilling".to_string(), "50.0% 0:04".to_string())]]);
        n.slots(&row("decode", 1000), &mut p, t0 + Duration::from_secs(4));
        assert_eq!(n.rows("Thinking", Some(t0), t0 + Duration::from_secs(6), &c), [[("Thinking".to_string(), "0:02".to_string())]]);
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_answer_at_once() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tell.send(show::window()).unwrap();
            for _ in 0..30 { show::rest(Duration::from_millis(100)); }
        });
        let window = told.recv().unwrap();
        assert_ne!(window, 0);
        let began = Instant::now();
        for _ in 0..50 { assert_ne!(unsafe { SendMessageTimeoutW(window as _, WM_NULL, 0, 0, SMTO_NORMAL, 1000, std::ptr::null_mut()) }, 0); }
        assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
    }

    #[test]
    fn numbers_and_chat_stand_as_chosen() {
        let screen = [100, 0, 1920, 1080];
        let at = |corner: &str, place: &str| layout((90, 120), screen, 8, &Choice { corner: corner.into(), place: place.into(), feed: true, wide: 420, high: 260, ..Default::default() });
        // Left to itself the chat grows away from the corner.
        assert_eq!(at("bottom-left", ""), ([108, 952, 90, 120], [108, 684, 420, 260]));
        assert_eq!(at("top-right", ""), ([1922, 8, 90, 120], [1592, 136, 420, 260]));
        // The chat over the numbers, also at the top and halfway.
        assert_eq!(at("top-right", "above"), ([1922, 276, 90, 120], [1592, 8, 420, 260]));
        assert_eq!(at("middle-right", "above"), ([1922, 614, 90, 120], [1592, 346, 420, 260]));
        assert_eq!(at("middle-left", "below"), ([108, 346, 90, 120], [108, 474, 420, 260]));
        // Beside them on either side.
        assert_eq!(at("bottom-left", "right"), ([108, 952, 90, 120], [206, 812, 420, 260]));
        assert_eq!(at("top-right", "left"), ([1922, 8, 90, 120], [1494, 8, 420, 260]));
        assert_eq!(at("top-right", "right"), ([1494, 8, 90, 120], [1592, 8, 420, 260]));
        // In every position nothing leaves the screen or lies over the other, however large the chat is.
        for corner in ["top-left", "top-right", "middle-left", "middle-right", "bottom-left", "bottom-right"] { for place in ["above", "below", "left", "right"] { for size in [260, 9000] {
            let (n, f) = layout((90, 120), screen, 8, &Choice { corner: corner.into(), place: place.into(), feed: true, wide: size, high: size, ..Default::default() });
            for r in [n, f] { assert!(r[0] >= 108 && r[1] >= 8 && r[0] + r[2] <= 2012 && r[1] + r[3] <= 1072, "{corner} {place} {r:?}"); }
            assert!(n[0] + n[2] <= f[0] || f[0] + f[2] <= n[0] || n[1] + n[3] <= f[1] || f[1] + f[3] <= n[1], "{corner} {place}: {n:?} {f:?}");
        } } }
        // Alone, each takes the place itself, and a screen twice as high gets twice the pixels.
        let c = |feed| Choice { corner: "middle-right".into(), feed, wide: 420, high: 260, ..Default::default() };
        assert_eq!(layout((90, 120), screen, 8, &c(false)).0, [1922, 480, 90, 120]);
        assert_eq!(layout((0, 0), [0, 0, 3840, 2160], 16, &c(true)).1, [2984, 820, 840, 520]);
    }

    /// Writes what the overlay looks like over a bright and a dark ground, to be looked at.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn paints() {
        let n = Numbers { up: true, state: "decode".into(), speed: 48.0, cache: Some(0.99), used: 84_000, room: 131_072, prefill: 2150.0, gpu: Some(3.1e10), ..Default::default() };
        let order = ["doing", "speed", "cache", "context", "prefill", "gpu"].map(String::from).to_vec();
        let said = [("user", "Continue playing the game!"), ("said", "Market drifted down. Tomota ¥8,126, Hardbank ¥21,074. I'll buy 1 Tomota on Monday after tax."), ("user", "Finish up your move, save, then break."), ("said", "Finishing up: dismissing the news, pausing, then saving."), ("did", "The save list is open. The oldest row is at the bottom, so I press Down until it is marked.")].map(|(a, b)| (a.to_string(), b.to_string()));
        let (w, h) = (1920, 1080);
        let mut img = image::RgbImage::from_fn(w, h, |x, y| if x < w / 2 { image::Rgb([20, 60 + (y / 12) as u8, 40]) } else { image::Rgb([235, 235, 225 - (y / 12) as u8]) });
        for (corner, by, columns) in [("bottom-left", "above", 2), ("top-right", "left", 1), ("top-left", "right", 3), ("middle-right", "above", 1)] {
            let c = Choice { corner: corner.into(), place: by.into(), feed: true, wide: 420, high: 260, columns, order: order.clone(), ..Default::default() };
            let (right, edge) = (corner.ends_with("right"), 7);
            let a = show::draw(&n.rows("Thinking", Some(Instant::now() - Duration::from_secs(83)), Instant::now(), &c), 15, right);
            let ([nx, ny, ..], [x, y, fw, fh]) = layout((a.1, a.2), [0, 0, w as i32, h as i32], edge, &c);
            let at = (nx, ny);
            for ((p, pw, ph), (x, y)) in [(show::feed(&said, fw, fh, 15, 60), (x, y)), (a, at)] {
                for j in 0..ph { for i in 0..pw {
                    let k = ((j * pw + i) * 4) as usize; let to = img.get_pixel_mut((x + i) as u32, (y + j) as u32);
                    for c in 0..3 { to.0[c] = (p[k + 2 - c] as u32 + to.0[c] as u32 * (255 - p[k + 3] as u32) / 255).min(255) as u8; }
                } }
            }
        }
        img.save(std::env::var("PAINT").unwrap()).unwrap();
    }
}
