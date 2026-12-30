//! Rings and words on the user's screen, for a model that shows them something: where a button is, or what it is about to press.
//! Clicks go through them, and the model's own pictures do not show them.
use crate::pointer::{self, Choice};
use crate::readout::show;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Around which point of the desktop, how wide and high, and what stands under it.
#[derive(Clone, PartialEq, Debug)]
pub struct Mark { pub at: (i32, i32), pub size: (i32, i32), pub words: String }
/// What is to be seen, and until when.
pub type Shared = Arc<Mutex<Option<(Instant, Vec<Mark>)>>>;
/// More would only hide the screen.
pub const MOST: usize = 6;

/// One mark as a picture, already multiplied by how solid each pixel is, and where its left top lies.
fn paint(m: &Mark, c: &Choice) -> ((Vec<u8>, i32, i32), (i32, i32)) {
    const THICK: f64 = 4.0;
    const RIM: i32 = 10;
    let (ring_w, ring_h) = (m.size.0.max(24) + 2 * RIM, m.size.1.max(24) + 2 * RIM);
    let words: String = m.words.trim().chars().take(60).collect();
    let (letters, text_w, text_h) = if words.is_empty() { (vec![], 0, 0) } else { pointer::words(&words, 22) };
    let (tag_w, tag_h) = if words.is_empty() { (0, 0) } else { (text_w + 20, text_h + 10) };
    let (w, h) = (ring_w.max(tag_w), ring_h + if tag_h > 0 { tag_h + 6 } else { 0 });
    let fill = pointer::color(&c.color);
    let light = fill[0] as f64 * 0.3 + fill[1] as f64 * 0.59 + fill[2] as f64 * 0.11 > 140.0;
    let mut out = vec![0u8; (w * h * 4) as usize];
    let mut lay = |x: i32, y: i32, rgb: [u8; 3], cover: f64| {
        if cover <= 0.0 { return; }
        let i = ((y * w + x) * 4) as usize;
        for (k, v) in [rgb[2], rgb[1], rgb[0], 255].into_iter().enumerate() { out[i + k] = (v as f64 * cover + out[i + k] as f64 * (1.0 - cover)).round() as u8; }
    };
    // How far a point is from the edge of a box with round corners; less than nothing inside.
    let away = |x: i32, y: i32, (left, top, wide, high): (i32, i32, i32, i32), round: f64| {
        let (px, py) = (x as f64 + 0.5 - left as f64 - wide as f64 / 2.0, y as f64 + 0.5 - top as f64 - high as f64 / 2.0);
        let (qx, qy) = (px.abs() - wide as f64 / 2.0 + round, py.abs() - high as f64 / 2.0 + round);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
    };
    let ring = ((w - ring_w) / 2 + RIM / 2, RIM / 2, ring_w - RIM, ring_h - RIM);
    let round = if m.size.0 == m.size.1 { ring.2 as f64 / 2.0 } else { 12.0 };
    for y in 0..ring_h { for x in 0..w {
        let d = away(x, y, ring, round).abs();
        lay(x, y, [0, 0, 0], (THICK / 2.0 + 2.0 - d).clamp(0.0, 1.0) * 0.55);
        lay(x, y, fill, (THICK / 2.0 + 0.5 - d).clamp(0.0, 1.0));
    } }
    let tag = ((w - tag_w) / 2, ring_h + 6, tag_w, tag_h);
    for y in 0..tag_h { for x in 0..tag_w {
        let cover = (0.5 - away(tag.0 + x, tag.1 + y, tag, 9.0)).clamp(0.0, 1.0);
        lay(tag.0 + x, tag.1 + y, fill, cover);
        let (lx, ly) = (x - 10, y - 5);
        if lx >= 0 && ly >= 0 && lx < text_w && ly < text_h { lay(tag.0 + x, tag.1 + y, if light { [0; 3] } else { [255; 3] }, letters[(ly * text_w + lx) as usize] as f64 / 255.0 * cover); }
    } }
    ((out, w, h), (m.at.0 - w / 2, m.at.1 - ring_h / 2))
}

/// Draws until the helper ends.
pub fn serve(folder: std::path::PathBuf, marks: Shared, over: Arc<AtomicBool>) {
    let (mut windows, mut shown): (Vec<isize>, Vec<Mark>) = (vec![], vec![]);
    while !over.load(Ordering::Relaxed) {
        let now: Vec<Mark> = {
            let mut m = marks.lock().unwrap_or_else(|e| e.into_inner());
            if m.as_ref().is_some_and(|(until, _)| Instant::now() >= *until) { *m = None; }
            m.as_ref().map(|(_, m)| m.clone()).unwrap_or_default()
        };
        if now != shown {
            let c = pointer::choice(&folder);
            while windows.len() < now.len() { let w = show::window(); if w == 0 { return; } windows.push(w); }
            for (n, w) in windows.iter().enumerate() {
                match now.get(n) {
                    Some(m) => {
                        let (picture, (x, y)) = paint(m, &c);
                        show::put(*w, &picture, x, y);
                        unsafe { ShowWindow(*w as _, SW_SHOWNOACTIVATE); SetWindowPos(*w as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
                    }
                    None => unsafe { ShowWindow(*w as _, SW_HIDE); },
                }
            }
            shown = now;
        }
        show::rest(Duration::from_millis(if shown.is_empty() { 80 } else { 30 }));
    }
    for w in windows { unsafe { DestroyWindow(w as _); } }
}

/// Whether a click does something that cannot be taken back, by what the model says is there. In words of the languages Tephra
/// writes down most; a game has its own buttons and is left out by the one who asks.
pub fn risky(what: &str) -> bool {
    const WORDS: [&str; 34] = ["send", "submit", "post", "publish", "tweet", "reply", "delete", "remove", "erase", "discard", "pay", "purchase", "buy", "checkout", "transfer", "unsubscribe", "uninstall", "format", "overwrite", "wipe", "revoke",
        "deactivate", "terminate", "senden", "absenden", "löschen", "bezahlen", "kaufen", "enviar", "eliminar", "borrar", "envoyer", "supprimer", "payer"];
    // Words that make it the way to something, or away from it.
    const HARMLESS: [&str; 16] = ["cancel", "field", "tab", "menu", "list", "folder", "search", "checkbox", "link to", "undo", "abbrechen", "row", "column", "cell", "input", "box"];
    let what = what.to_lowercase();
    if HARMLESS.iter().any(|h| what.contains(h)) { return false; }
    if ["place order", "place the order", "order now", "empty trash", "empty recycle", "sign out of all", "factory reset"].iter().any(|p| what.contains(p)) { return true; }
    what.split(|c: char| !c.is_alphanumeric()).any(|w| WORDS.contains(&w))
}
/// The same for a key press, by the keys and by what the model says they do: "sends the message".
pub fn risky_keys(keys: &str, does: &str) -> bool {
    let keys = keys.to_lowercase().replace(' ', "");
    // Past the recycle bin, whatever it is said to be for.
    if ["shift+delete", "shift+del"].contains(&keys.as_str()) { return true; }
    let last = keys.rsplit('+').next().unwrap_or_default();
    if !["enter", "return", "delete", "del", "d", "backspace", "space"].contains(&last) || (last == "d" && !keys.contains('+')) { return false; }
    let does = does.to_lowercase();
    risky(&does) || does.split(|c: char| !c.is_alphanumeric()).any(|w| ["sends", "submits", "posts", "publishes", "deletes", "removes", "pays", "buys", "orders", "transfers"].contains(&w))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_what_cannot_be_taken_back_waits() {
        for yes in ["Send expense button", "Delete", "Permanently delete 3 files", "Pay now", "Post", "Place order button", "Konto löschen"] { assert!(risky(yes), "{yes}"); }
        for no in ["Supplier field", "Sent folder", "Delete checkbox", "Cancel sending", "Next page arrow", "Search box", "Posts tab", "Reply field", "Category", "Yes", ""] { assert!(!risky(no), "{no}"); }
    }
    #[test]
    fn a_key_that_sends_waits_too() {
        for (k, d) in [("enter", "sends the message"), ("ctrl+enter", "Send the mail"), ("delete", "deletes the file"), ("shift+delete", ""), ("Return", "submits the form")] { assert!(risky_keys(k, d), "{k} {d}"); }
        for (k, d) in [("enter", ""), ("enter", "starts the search"), ("enter", "new line"), ("d", "sends the player right"), ("ctrl+s", "saves it"), ("delete", "clears the letter"), ("w", "")] { assert!(!risky_keys(k, d), "{k} {d}"); }
    }
    #[test]
    fn a_ring_leaves_its_middle_free() {
        let c = Choice::default();
        let ((p, w, h), at) = paint(&Mark { at: (500, 400), size: (68, 68), words: String::new() }, &c);
        let solid = |x: i32, y: i32| p[((y * w + x) * 4 + 3) as usize];
        assert_eq!((w, h, at), (88, 88, (456, 356)));
        assert!(solid(44, 44) == 0 && solid(0, 0) == 0 && solid(44, 5) > 200 && solid(5, 44) > 200);
        let ((p, w, h), at) = paint(&Mark { at: (500, 400), size: (200, 40), words: "Click here".into() }, &c);
        assert!(h > 60 && at.1 == 370 && w >= 220 && p[((((h - 8) * w) + w / 2) * 4 + 3) as usize] > 200, "the words stand under it");
    }
}
