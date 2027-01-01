//! The model's own cursor on the screen, in the color the user chose, with a name if they want one. It shows only where the
//! window the model works in can be seen, so it never lies over what the user has in front of it.
use crate::readout::show;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Choice {
    /// Whether the model may work in a window with a mouse of its own at all.
    pub own: bool,
    pub show: bool, pub color: String, pub outline: String, pub name: String, pub size: u32,
    /// Whether it also shows in games, which draw a cursor themselves, and in recordings.
    pub games: bool, pub recorded: bool,
    /// Whether the model goes on in a window the user minimizes.
    pub unseen: bool,
    /// Whether Tephra may move the user's own mouse for the model: in a window both use, and for programs that take nothing else.
    pub share: bool,
    /// Whether a click that cannot be taken back is shown first and waits a moment.
    pub careful: bool,
    /// Whether the monitor it works on has a glowing edge meanwhile.
    pub border: bool,
    /// Whether Tephra reads its answers aloud now. "Turn it up" then means that voice.
    pub talks: bool,
}
impl Default for Choice {
    fn default() -> Self { Choice { own: false, show: true, color: "#ff6a2b".into(), outline: "#ffffff".into(), name: "Tephra".into(), size: 100, games: false, recorded: false, unseen: true, share: false, careful: true, border: true, talks: false } }
}
pub fn file(folder: &Path) -> PathBuf { folder.with_file_name("pointer.json") }
pub fn choice(folder: &Path) -> Choice { std::fs::read(file(folder)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

/// Where the model's mouse is: in which window, at which point of the desktop, and when it moved and pressed last.
#[derive(Clone, Copy, Default)]
pub struct Place { pub window: usize, pub at: (i32, i32), pub game: bool, pub moved: Option<Instant>, pub pressed: Option<Instant> }
pub type Shared = Arc<Mutex<Place>>;

/// It goes to its next point in this time, and is gone when the model has not used it for a while.
const GLIDE: Duration = Duration::from_millis(220);
const IDLE: Duration = Duration::from_secs(30);
const PRESSED: Duration = Duration::from_millis(160);

/// Quick at first and soft at the end.
fn along(from: (i32, i32), to: (i32, i32), part: f64) -> (i32, i32) {
    let k = 1.0 - (1.0 - part.clamp(0.0, 1.0)).powi(3);
    let way = |a: i32, b: i32| a + ((b - a) as f64 * k).round() as i32;
    (way(from.0, to.0), way(from.1, to.1))
}

/// Draws the cursor until the helper ends.
pub fn serve(folder: PathBuf, place: Shared, over: Arc<AtomicBool>) {
    let mut window = 0;
    let (mut shown, mut from, mut now, mut last) = (String::new(), (0, 0), (0, 0), Place::default());
    let (mut chosen, mut read) = (Choice::default(), None::<Instant>);
    let mut pictures: [(Vec<u8>, i32, i32); 2] = Default::default();
    while !over.load(Ordering::Relaxed) {
        // A change in the settings shows within half a second.
        if read.is_none_or(|at| at.elapsed() > Duration::from_millis(500)) {
            read = Some(Instant::now());
            let next = choice(&folder);
            if next != chosen || pictures[0].0.is_empty() {
                chosen = next;
                pictures = [paint(&chosen, 1.0), paint(&chosen, 0.86)];
                shown.clear();
                if window != 0 { unsafe { SetWindowDisplayAffinity(window as _, if chosen.recorded { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE }); } }
            }
        }
        let p = *place.lock().unwrap_or_else(|e| e.into_inner());
        if p.at != last.at || p.window != last.window { from = if last.window == p.window && last.moved.is_some() { now } else { p.at }; }
        last = p;
        let since = p.moved.map(|m| m.elapsed());
        now = along(from, p.at, since.map_or(1.0, |s| s.as_secs_f64() / GLIDE.as_secs_f64()));
        let seen = |(x, y): (i32, i32)| unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) as usize } == p.window;
        let show = chosen.own && chosen.show && p.window != 0 && (chosen.games || !p.game) && since.is_some_and(|s| s < IDLE) && seen(now);
        if show {
            if window == 0 {
                window = show::window();
                if window == 0 { return; }
                if chosen.recorded { unsafe { SetWindowDisplayAffinity(window as _, WDA_NONE); } }
            }
            let down = p.pressed.is_some_and(|at| at.elapsed() < PRESSED);
            let next = format!("{now:?}{down}");
            if next != shown {
                // The tip stays on the point, whatever lies around it.
                show::put(window, &pictures[down as usize], now.0 - EDGE, now.1 - EDGE);
                if shown.is_empty() { unsafe { ShowWindow(window as _, SW_SHOWNOACTIVATE); SetWindowPos(window as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
                shown = next;
            }
        } else if !shown.is_empty() { unsafe { ShowWindow(window as _, SW_HIDE); } shown.clear(); }
        let busy = since.is_some_and(|s| s < GLIDE + PRESSED);
        show::rest(Duration::from_millis(if busy { 8 } else { 60 }));
    }
    if window != 0 { unsafe { DestroyWindow(window as _); } }
}

/// Room around the tip for the outline.
const EDGE: i32 = 4;
/// The arrow, with its tip at 0, 0.
const ARROW: [(f64, f64); 7] = [(0.0, 0.0), (0.0, 17.0), (3.9, 13.3), (6.6, 19.5), (9.2, 18.4), (6.6, 12.3), (12.0, 12.3)];

pub fn color(hex: &str) -> [u8; 3] {
    let n = hex.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0xff6a2b);
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}
/// How far a point is from the arrow; nothing inside it.
fn apart(x: f64, y: f64) -> f64 {
    let (mut inside, mut least) = (false, f64::MAX);
    for n in 0..ARROW.len() {
        let ((ax, ay), (bx, by)) = (ARROW[n], ARROW[(n + 1) % ARROW.len()]);
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax { inside = !inside; }
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        least = least.min((x - ax - t * dx).hypot(y - ay - t * dy));
    }
    if inside { 0.0 } else { least }
}

/// The cursor as a picture with see-through surroundings. `press` makes the arrow smaller for a moment.
pub fn paint(c: &Choice, press: f64) -> (Vec<u8>, i32, i32) {
    let size = c.size.clamp(50, 300) as f64 / 100.0 * 1.5;
    let (fill, line) = (color(&c.color), color(&c.outline));
    let name: String = c.name.trim().chars().take(24).collect();
    let height = (12.0 * size).round() as i32;
    let (letters, wide, high) = if name.is_empty() { (vec![], 0, 0) } else { words(&name, height) };
    let (pad, tag_x, tag_y) = ((4.0 * size) as i32, EDGE + (11.0 * size) as i32, EDGE + (19.0 * size) as i32);
    let (tag_w, tag_h) = if name.is_empty() { (0, 0) } else { (wide + 2 * pad, high + pad) };
    let (w, h) = ((EDGE * 2 + (13.0 * size) as i32).max(tag_x + tag_w + 1), (EDGE * 2 + (20.0 * size) as i32 + 2).max(tag_y + tag_h + 1));
    let mut out = vec![0u8; (w * h * 4) as usize];
    let mut lay = |x: i32, y: i32, rgb: [u8; 3], cover: f64| {
        let i = ((y * w + x) * 4) as usize;
        for (k, v) in [rgb[2], rgb[1], rgb[0], 255].into_iter().enumerate() { out[i + k] = (v as f64 * cover + out[i + k] as f64 * (1.0 - cover)).round() as u8; }
    };
    // The name stands on the cursor's color, in black or white, whichever can be read there.
    let light = fill[0] as f64 * 0.3 + fill[1] as f64 * 0.59 + fill[2] as f64 * 0.11 > 140.0;
    let round = (tag_h as f64 / 3.0).min(5.0 * size);
    for y in 0..tag_h { for x in 0..tag_w {
        let corner = |v: i32, all: i32| { let v = v as f64 + 0.5; (round - v).max(v - (all as f64 - round)).max(0.0) };
        let cover = (round - corner(x, tag_w).hypot(corner(y, tag_h)) + 0.5).clamp(0.0, 1.0);
        lay(tag_x + x, tag_y + y, fill, cover);
        let (lx, ly) = (x - pad, y - pad / 2);
        if lx >= 0 && ly >= 0 && lx < wide && ly < high { lay(tag_x + x, tag_y + y, if light { [0; 3] } else { [255; 3] }, letters[(ly * wide + lx) as usize] as f64 / 255.0 * cover); }
    } }
    let (real, thick) = (size * press, 1.25);
    for y in 0..h.min(EDGE * 2 + (20.0 * size) as i32 + 2) { for x in 0..w.min(EDGE * 2 + (13.0 * size) as i32) {
        // Looked at in sixteen places, so that the edges are smooth.
        let (mut inner, mut outer) = (0, 0);
        for n in 0..16 {
            let at = |v: i32, k: i32| (v - EDGE) as f64 / real + (k as f64 + 0.5) / 4.0 / real;
            let d = apart(at(x, n % 4), at(y, n / 4));
            inner += (d == 0.0) as i32; outer += (d <= thick) as i32;
        }
        lay(x, y, line, outer as f64 / 16.0);
        lay(x, y, fill, inner as f64 / 16.0);
    } }
    (out, w, h)
}

/// How much of each pixel some words cover.
pub fn words(name: &str, height: i32) -> (Vec<u8>, i32, i32) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let font = CreateFontW(-height, 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, wide("Segoe UI").as_ptr());
        let first = SelectObject(dc, font);
        let (s, mut z) = (wide(name), SIZE { cx: 0, cy: 0 });
        GetTextExtentPoint32W(dc, s.as_ptr(), s.len() as i32 - 1, &mut z);
        let mut form: BITMAPINFO = std::mem::zeroed();
        form.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: z.cx, biHeight: -z.cy, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &form, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let mut out = vec![0; (z.cx * z.cy) as usize];
        if !bitmap.is_null() {
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32); SetTextColor(dc, 0xFFFFFF);
            TextOutW(dc, 0, 0, s.as_ptr(), s.len() as i32 - 1);
            GdiFlush();
            for (o, p) in out.iter_mut().zip(std::slice::from_raw_parts(bits as *const u8, (z.cx * z.cy * 4) as usize).chunks_exact(4)) { *o = p[1]; }
            SelectObject(dc, old); DeleteObject(bitmap);
        }
        SelectObject(dc, first); DeleteObject(font); DeleteDC(dc);
        (out, z.cx, z.cy)
    }
}

/// Whether a window belongs to a game, by where its program lies or by what draws it.
pub fn game(window: usize, path: &str) -> bool {
    let mut name = [0u16; 100];
    let n = unsafe { GetClassNameW(window as _, name.as_mut_ptr(), name.len() as i32) };
    let (class, path) = (String::from_utf16_lossy(&name[..n.max(0) as usize]), path.to_lowercase());
    ["\\steamapps\\", "\\epic games\\", "\\gog games\\", "\\xboxgames\\", "\\riot games\\"].iter().any(|p| path.contains(p))
        || ["SDL_app", "YYGameMakerYY", "UnityWndClass", "UnrealWindow", "GLFW30", "Engine"].contains(&class.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_may_be_half_there() {
        let c: Choice = serde_json::from_str(r##"{"color":"#00aaff","name":""}"##).unwrap();
        assert!(!c.own && c.show && !c.share && !c.games && c.color == "#00aaff" && c.name.is_empty() && c.size == 100);
        assert_eq!((color("#00aaff"), color("nonsense")), ([0, 170, 255], [255, 106, 43]));
    }

    #[test]
    fn it_glides_and_arrives() {
        assert_eq!((along((0, 0), (100, 50), 0.0), along((0, 0), (100, 50), 1.0), along((0, 0), (100, 50), 7.0)), ((0, 0), (100, 50), (100, 50)));
        let half = along((0, 0), (100, 0), 0.5).0;
        assert!(half > 80 && half < 95, "soft at the end: {half}");
    }

    #[test]
    fn it_is_painted_as_chosen() {
        let c = Choice { color: "#00aaff".into(), outline: "#000000".into(), ..Default::default() };
        let (p, w, h) = paint(&c, 1.0);
        let at = |x: i32, y: i32| { let i = ((y * w + x) * 4) as usize; [p[i + 2], p[i + 1], p[i], p[i + 3]] };
        assert_eq!(at(EDGE + 5, EDGE + 12), [0, 170, 255, 255], "inside the arrow");
        assert_eq!(at(EDGE - 1, EDGE + 12), [0, 0, 0, 255], "its outline");
        assert_eq!(at(w - 1, 0)[3], 0, "nothing around it");
        // Already multiplied by how solid it is, as Windows wants it.
        assert!(p.chunks(4).all(|q| q[0] <= q[3] && q[1] <= q[3] && q[2] <= q[3]));
        let (_, bare, low) = paint(&Choice { name: " ".into(), ..c.clone() }, 1.0);
        assert!(bare < w && low < h, "no name, no tag");
        let (_, big, _) = paint(&Choice { size: 200, ..c }, 1.0);
        assert!(big > w * 3 / 2);
    }

    /// Writes some cursors into a picture, to be looked at.
    #[test]
    #[ignore]
    fn paints() {
        let mut img = image::RgbImage::from_fn(760, 220, |x, _| if x < 380 { image::Rgb([246, 246, 246]) } else { image::Rgb([28, 30, 36]) });
        let c = Choice::default();
        for (n, c) in [c.clone(), Choice { color: "#1a73e8".into(), name: "Glimmer".into(), ..c.clone() }, Choice { color: "#ffd400".into(), outline: "#000000".into(), name: "Glimmer".into(), size: 160, ..c.clone() }, Choice { name: "".into(), ..c }].iter().enumerate() {
            for side in 0..2 {
                let (p, w, h) = paint(c, 1.0);
                for y in 0..h { for x in 0..w {
                    let i = ((y * w + x) * 4) as usize; let to = img.get_pixel_mut((20 + side * 380 + [0, 95, 195, 320][n] + x).min(759) as u32, (40 + y) as u32);
                    for k in 0..3 { to.0[k] = (p[i + 2 - k] as u32 + to.0[k] as u32 * (255 - p[i + 3] as u32) / 255) as u8; }
                } }
            }
        }
        img.save(std::env::var("PAINT").unwrap()).unwrap();
    }
}
