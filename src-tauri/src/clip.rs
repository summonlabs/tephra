//! What a window showed while an action ran, for a model that can watch video. A picture is taken when an action is over; an error
//! that flashed up, a card that flew by or a message that came and went would never be seen. Glimmer reads a clip in Basalt at up to
//! 256 tokens for two frames, where a picture takes 1900. Tried on 2026-12-29: from the last picture alone it saw "Saved", with the
//! clip also the "ERROR 4417" before it, for 621 tokens more.
use image::{codecs::jpeg::JpegEncoder, RgbImage};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};
use std::time::{Duration, Instant};

/// The small copies that are compared, and the size a frame has in the clip.
const WIDE: usize = 960;
const HIGH: usize = 540;
/// Between two looks. Taking one costs the window's program about 14 ms.
const EVERY: Duration = Duration::from_millis(120);
/// More frames than this say no more about one action.
const MOST: usize = 4;
/// For how long something has to stand still to be a message.
const HELD: Duration = Duration::from_millis(220);
/// The longest that is watched, as a wait may take two minutes.
const LOOKS: usize = 1100;
/// How many of 576 squares have to be unlike both pictures the model gets anyway, so that a frame is worth showing.
const NEWS: usize = 12;
const SQUARE: usize = 30;

type Frame = (Duration, Vec<u8>);

/// Stands before every clip; the relay knows them by it.
pub const CLIP: &str = "What this window showed in between, in order, as a clip";
/// Lets the screen tools make clips, or not: only for a model that watches them. It is a file beside the switch of the tools.
pub fn allow(folder: &std::path::Path, model: Option<&serde_json::Value>) {
    let (file, watches) = (folder.with_file_name("clips"), model.is_some_and(|m| m["architecture"]["input_modalities"].as_array().is_some_and(|a| a.iter().any(|x| x == "video"))));
    if watches { let _ = std::fs::write(file, "on"); } else { let _ = std::fs::remove_file(file); }
}
pub fn allowed(folder: &std::path::Path) -> bool { folder.with_file_name("clips").exists() }

/// Where two pictures differ, in squares of 30 x 30.
fn unlike(a: &[u8], b: &[u8]) -> Vec<bool> {
    let across = WIDE / SQUARE;
    (0..across * (HIGH / SQUARE)).map(|s| {
        let (x, y) = (s % across * SQUARE, s / across * SQUARE);
        let other = (0..SQUARE * SQUARE / 9).filter(|n| { let p = ((y + n / (SQUARE / 3) * 3) * WIDE + x + n % (SQUARE / 3) * 3) * 4; (0..3).any(|c| a[p + c].abs_diff(b[p + c]) > 40) }).count();
        other > 8
    }).collect()
}

/// The frames that show what neither the picture before nor the one after does, spread over the time and in order. Squares that
/// change nearly all the time, such as a clock or a drifting background, are no news.
fn telling(before: &[u8], after: &[u8], frames: &[Frame], whole: Duration) -> Vec<usize> {
    if frames.len() < 2 || before.len() != WIDE * HIGH * 4 || after.len() != before.len() || frames.iter().any(|f| f.1.len() != before.len()) { return vec![]; }
    let news: Vec<Vec<bool>> = frames.iter().map(|f| unlike(before, &f.1).into_iter().zip(unlike(after, &f.1)).map(|(a, b)| a && b).collect()).collect();
    let moves: Vec<Vec<bool>> = frames.windows(2).map(|w| unlike(&w[0].1, &w[1].1)).collect();
    let restless: Vec<bool> = (0..news[0].len()).map(|s| frames.len() >= 6 && moves.iter().filter(|m| m[s]).count() * 10 >= moves.len() * 7).collect();
    // Words that show up stand still for a moment. What looks different in every frame is movement, such as a figure that walks by or
    // one picture that turns into the next. A clip of that costs the model a third of a second and tells it nothing.
    let held = |n: usize, s: usize| {
        let first = (0..n).rev().take_while(|k| !moves[*k][s]).last().unwrap_or(n);
        let next = (n..moves.len()).find(|k| moves[*k][s]).map_or(whole, |k| frames[k + 1].0);
        next.saturating_sub(frames[first].0) >= HELD
    };
    let much = |n: usize| (0..restless.len()).filter(|s| news[n][*s] && !restless[*s] && held(n, *s)).count();
    let found: Vec<usize> = (0..frames.len()).filter(|n| much(*n) >= NEWS).collect();
    // One that looks like the frame before it adds nothing.
    let mut kept: Vec<usize> = vec![];
    for n in found { if kept.last().is_none_or(|k| unlike(&frames[*k].1, &frames[n].1).iter().filter(|d| **d).count() >= NEWS / 2) { kept.push(n); } }
    if kept.len() > MOST { kept = (0..MOST).map(|n| kept[n * (kept.len() - 1) / (MOST - 1)]).collect(); }
    kept
}

/// An AVI file whose frames are JPEG pictures. FFmpeg, which Basalt reads videos with, takes it, and it needs no encoder here.
fn avi(frames: &[Vec<u8>], fps: u32) -> Vec<u8> {
    let n32 = |v: &[u32]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let chunk = |id: &[u8; 4], d: &[u8]| { let mut o = id.to_vec(); o.extend((d.len() as u32).to_le_bytes()); o.extend(d); if d.len() % 2 == 1 { o.push(0); } o };
    let list = |kind: &[u8; 4], d: Vec<u8>| { let mut o = kind.to_vec(); o.extend(d); chunk(b"LIST", &o) };
    let (count, big, w, h) = (frames.len() as u32, frames.iter().map(Vec::len).max().unwrap_or(0) as u32, WIDE as u32, HIGH as u32);
    let avih = n32(&[1_000_000 / fps, big * fps, 0, 0x10, count, 0, 1, big, w, h, 0, 0, 0, 0]);
    let mut strh = b"vidsMJPG".to_vec();
    strh.extend(n32(&[0, 0, 0, 1, fps, 0, count, big, u32::MAX, 0]));
    strh.extend([0u16, 0, w as u16, h as u16].iter().flat_map(|n| n.to_le_bytes()));
    let mut strf = n32(&[40, w, h]);
    strf.extend([1u16, 24].iter().flat_map(|n| n.to_le_bytes()));
    strf.extend(b"MJPG");
    strf.extend(n32(&[w * h * 3, 0, 0, 0, 0]));
    let (mut movi, mut index, mut at) = (vec![], vec![], 4u32);
    for f in frames {
        index.extend(b"00dc"); index.extend(n32(&[0x10, at, f.len() as u32]));
        let c = chunk(b"00dc", f);
        at += c.len() as u32;
        movi.extend(c);
    }
    let streams = list(b"strl", [chunk(b"strh", &strh), chunk(b"strf", &strf)].concat());
    let mut body = b"AVI ".to_vec();
    body.extend(list(b"hdrl", [chunk(b"avih", &avih), streams].concat()));
    body.extend(list(b"movi", movi));
    body.extend(chunk(b"idx1", &index));
    chunk(b"RIFF", &body)
}

/// Watches a window until it is stopped.
pub struct Watching { over: Arc<AtomicBool>, frames: Arc<Mutex<Vec<Frame>>>, thread: Option<std::thread::JoinHandle<()>>, began: Instant }
impl Watching {
    /// `look` gives a small copy of the window, 960 x 540.
    pub fn begin(look: impl Fn() -> Vec<u8> + Send + 'static) -> Self {
        let (over, frames) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::<Frame>::new())));
        let (ends, all, began) = (over.clone(), frames.clone(), Instant::now());
        let thread = std::thread::spawn(move || {
            let mut every = EVERY;
            while !ends.load(Ordering::Relaxed) {
                let (at, now) = (began.elapsed(), look());
                let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
                // What looks the same as before needs no place, but its time counts for what is restless.
                if all.last().is_none_or(|l| l.1 != now) { all.push((at, now)); }
                // Two megabytes each: in a long wait every second one goes, and from then on it looks half as often.
                if all.len() >= 48 { let mut n = 0; all.retain(|_| { n += 1; n % 2 == 1 }); every *= 2; }
                let looks = (began.elapsed().as_millis() / EVERY.as_millis()) as usize;
                drop(all);
                if looks > LOOKS { break; }
                std::thread::park_timeout(every);
            }
        });
        Watching { over, frames, thread: Some(thread), began }
    }
    /// The clip and in how many seconds it was, if there was something to see that neither picture shows.
    pub fn end(mut self, before: &[u8], after: &[u8]) -> Option<(Vec<u8>, usize, f64)> {
        let whole = self.began.elapsed();
        self.stop();
        let frames = std::mem::take(&mut *self.frames.lock().unwrap_or_else(|e| e.into_inner()));
        let kept = telling(before, after, &frames, whole);
        if kept.is_empty() { return None; }
        let jpegs: Vec<Vec<u8>> = kept.iter().filter_map(|n| {
            let p = &frames[*n].1;
            let picture = RgbImage::from_fn(WIDE as u32, HIGH as u32, |x, y| { let i = (y as usize * WIDE + x as usize) * 4; image::Rgb([p[i + 2], p[i + 1], p[i]]) });
            let mut jpeg = vec![];
            JpegEncoder::new_with_quality(&mut jpeg, 78).encode_image(&picture).ok()?;
            Some(jpeg)
        }).collect();
        // The model takes two frames a second. A single one is shown twice, as a clip of one frame has no length.
        let jpegs = if jpegs.len() == 1 { vec![jpegs[0].clone(), jpegs[0].clone()] } else { jpegs };
        Some((avi(&jpegs, 2), kept.len(), frames[*kept.last()?].0.as_secs_f64()))
    }
    fn stop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() { t.thread().unpark(); let _ = t.join(); }
    }
}
impl Drop for Watching { fn drop(&mut self) { self.stop(); } }

#[cfg(test)]
mod tests {
    use super::*;
    fn scene(boxes: &[(usize, usize, u8)]) -> Vec<u8> {
        let mut p = vec![40u8; WIDE * HIGH * 4];
        for (x, y, c) in boxes { for j in *y..y + 150 { for i in *x..x + 300 { p[(j * WIDE + i) * 4..][..3].fill(*c); } } }
        p
    }
    #[test]
    fn what_was_there_only_for_a_moment_is_kept() {
        let ms = Duration::from_millis;
        let (before, after, error) = (scene(&[]), scene(&[(300, 200, 200)]), scene(&[(500, 50, 250)]));
        let plain = [(ms(0), before.clone()), (ms(120), before.clone()), (ms(240), after.clone())];
        assert_eq!(telling(&before, &after, &plain, ms(360)), Vec::<usize>::new(), "both are in the pictures already");
        let flash = [(ms(0), before.clone()), (ms(120), error.clone()), (ms(240), error.clone()), (ms(360), after.clone())];
        assert_eq!(telling(&before, &after, &flash, ms(480)), [1], "once is enough");
        // A light that blinks all the time is no news.
        let blink: Vec<Frame> = (0..10).map(|n| (ms(n * 120), scene(&[(600, 300, if n % 2 == 0 { 90 } else { 220 })]))).collect();
        assert_eq!(telling(&before, &before, &blink, ms(1200)), Vec::<usize>::new());
        let walks: Vec<Frame> = (0..5).map(|n| (ms(n * 120), scene(&[(20 + n as usize * 160, 300, [220, 110, 180, 90, 240][n as usize])]))).collect();
        assert_eq!(telling(&before, &before, &walks, ms(600)), Vec::<usize>::new(), "movement is no message");
        assert!(telling(&before, &after, &flash[..1], ms(120)).is_empty() && telling(&[], &after, &flash, ms(480)).is_empty());
        let file = avi(&[vec![1, 2, 3], vec![4; 10]], 2);
        assert_eq!((&file[..4], &file[8..12], u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize), (&b"RIFF"[..], &b"AVI "[..], file.len() - 8));
    }
    #[test]
    fn a_window_is_watched_until_the_action_is_over() {
        let began = Instant::now();
        let w = Watching::begin(move || if (300..700).contains(&began.elapsed().as_millis()) { scene(&[(500, 50, 250)]) } else { scene(&[]) });
        std::thread::sleep(Duration::from_millis(1000));
        let (clip, frames, last) = w.end(&scene(&[]), &scene(&[])).unwrap();
        assert!(clip.starts_with(b"RIFF") && frames == 1 && (0.2..0.8).contains(&last), "{frames} {last}");
    }
}
