//! For developers only, with the feature "trace": keeps what a window showed after each action, so that rules for when to take the
//! next picture can be tried on it later. No program that is given out holds this.
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{atomic::{AtomicU32, Ordering}, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Frame = 0, End = 1, Picture = 2 }
/// Every action has a number. What still records the one before ends when it changes.
static NOW: AtomicU32 = AtomicU32::new(0);
static MARKS: Mutex<Vec<(u32, Instant, Kind)>> = Mutex::new(vec![]);
const EVERY: Duration = Duration::from_millis(45);
const LONGEST: Duration = Duration::from_millis(5000);

pub fn mark(kind: Kind, at: Instant) {
    let mut m = MARKS.lock().unwrap();
    // An action has one end and one picture. The wait asks for its end again and again.
    let mine = NOW.load(Ordering::SeqCst);
    if !m.iter().any(|(n, _, k)| *n == mine && *k == kind) { m.push((mine, at, kind)); }
}
/// Begins with an action, and goes on until the next one or nine seconds later.
pub fn begin(folder: &Path, name: &str, look: impl Fn() -> Vec<u8> + Send + 'static) {
    let mine = NOW.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(folder) = std::env::var_os("TEPHRA_TRACE").map(PathBuf::from).or_else(|| Some(folder.join("trace")).filter(|f| f.exists())) else { return };
    let _ = std::fs::create_dir_all(&folder);
    MARKS.lock().unwrap().retain(|(n, ..)| n + 3 > mine);
    let file = folder.join(format!("{}-{mine:04}-{name}.bin", std::process::id()));
    std::thread::spawn(move || {
        let (began, mut last, mut out) = (Instant::now(), Vec::new(), Vec::<u8>::new());
        let mut put = |kind: Kind, at: Duration, data: &[u8]| { out.push(kind as u8); out.extend((at.as_millis() as u32).to_le_bytes()); out.extend((data.len() as u32).to_le_bytes()); out.extend(data); };
        while began.elapsed() < LONGEST && NOW.load(Ordering::SeqCst) == mine {
            let (at, now) = (began.elapsed(), look());
            if last.len() != now.len() { last = vec![0; now.len()]; }
            let apart: Vec<u8> = now.iter().zip(&last).map(|(a, b)| a ^ b).collect();
            if apart.iter().any(|b| *b != 0) {
                let mut z = ZlibEncoder::new(vec![], Compression::fast());
                let _ = z.write_all(&apart);
                put(Kind::Frame, at, &z.finish().unwrap_or_default());
            } else { put(Kind::Frame, at, &[]); }
            last = now;
            std::thread::sleep(EVERY.saturating_sub(began.elapsed() - at));
        }
        for (_, at, kind) in MARKS.lock().unwrap().iter().filter(|(n, ..)| *n == mine) { put(*kind, at.saturating_duration_since(began), &[]); }
        let _ = std::fs::write(file, out);
    });
}

pub struct Trace { pub name: String, pub frames: Vec<(Duration, Arc<Vec<u8>>)>, pub end: Option<Duration>, pub picture: Option<Duration> }
pub fn read(file: &Path) -> Option<Trace> {
    let b = std::fs::read(file).ok()?;
    let mut t = Trace { name: file.file_stem()?.to_string_lossy().into(), frames: vec![], end: None, picture: None };
    let mut i = 0;
    while i + 9 <= b.len() {
        let (kind, at, n) = (b[i], Duration::from_millis(u32::from_le_bytes(b[i + 1..i + 5].try_into().ok()?) as u64), u32::from_le_bytes(b[i + 5..i + 9].try_into().ok()?) as usize);
        let data = b.get(i + 9..i + 9 + n)?;
        i += 9 + n;
        match kind {
            1 => t.end = Some(at),
            2 => t.picture = Some(at),
            _ if n == 0 => { let same = t.frames.last()?.1.clone(); t.frames.push((at, same)); }
            _ => {
                let mut apart = vec![];
                ZlibDecoder::new(data).read_to_end(&mut apart).ok()?;
                if let Some((_, l)) = t.frames.last() { for (a, b) in apart.iter_mut().zip(l.iter()) { *a ^= b; } }
                t.frames.push((at, Arc::new(apart)));
            }
        }
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settle::{limit, End, Settle};
    const WIDE: usize = 960;
    /// Which of the squares differ between two pictures by more than a shade.
    fn unlike(a: &[u8], b: &[u8]) -> Vec<bool> {
        const S: usize = 30;
        (0..32 * 18).map(|n| { let (x, y) = (n % 32 * S, n / 32 * S); (0..S * S).filter(|k| { let i = ((y + k / S) * WIDE + x + k % S) * 4; (0..3).any(|c| a[i + c].abs_diff(b[i + c]) > 24) }).count() > 36 }).collect()
    }
    /// Tries the rule on every recording in TEPHRA_TRACES: when it would have taken the picture, and how much of the window was still
    /// to change then, apart from what never rests.
    #[test]
    #[ignore]
    fn the_rule_on_what_was_recorded() {
        let folder = std::env::var("TEPHRA_TRACES").unwrap();
        let shift: u64 = std::env::var("SHIFT").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bin")).collect();
        files.sort_by_key(|p| p.file_name().unwrap().to_string_lossy().split('-').nth(1).and_then(|n| n.parse::<u32>().ok()));
        let (mut settle, mut restless, base) = (Settle::new(WIDE), 0u8, Instant::now());
        let (mut all, mut early, mut then_early) = (vec![], 0, 0);
        for t in files.iter().filter_map(|f| read(f)) {
            let (Some(end), Some(picture)) = (t.end, t.picture) else { continue };
            settle = settle.next();
            let (mut at, mut how, mut moved) = (None, None, vec![]);
            for (n, (when, shows)) in t.frames.iter().enumerate() {
                // Before the action it looks once, and then not again until that is over.
                if n > 0 && *when < end + Duration::from_millis(shift) { continue; }
                let now = base + *when;
                if n == 0 || settle.due(now) { settle.look(1, shows.to_vec(), now); if n > 0 { moved.push(settle.fresh()); } }
                if let Some(h) = settle.done(base + end, now, limit(restless)) { (at, how) = (Some(n), Some(h)); break; }
            }
            let Some(n) = at else { println!("{:28} not over within the recording ({:.2} s), then {:.2}", t.name, (t.frames.last().unwrap().0.saturating_sub(end)).as_secs_f64(), picture.saturating_sub(end).as_secs_f64()); continue };
            restless = if how == Some(End::Moving) { restless.saturating_add(1) } else { 0 };
            // What never rests is no part of the answer: squares that change in a third of all glances of the last part.
            let rest = &t.frames[n..];
            let mut moves = vec![0usize; 32 * 18];
            for w in rest.windows(2) { for (m, u) in moves.iter_mut().zip(unlike(&w[0].1, &w[1].1)) { *m += u as usize; } }
            let last = &rest.last().unwrap().1;
            let live = t.frames.iter().rposition(|f| f.0 <= picture).map_or(0, |k| unlike(&t.frames[k].1, last).iter().zip(&moves).filter(|(u, m)| **u && **m * 3 < rest.len().max(6)).count());
            then_early += (live >= 12) as usize;
            let left = unlike(&rest[0].1, last).iter().zip(&moves).filter(|(u, m)| **u && **m * 3 < rest.len().max(6)).count();
            let took = (rest[0].0.saturating_sub(end)).as_secs_f64();
            early += (left >= 12) as usize;
            println!("{:28} then {:.2}  now {took:.2}  {:?}  still to change {left}, then {live}{}", t.name, picture.saturating_sub(end).as_secs_f64(), how.unwrap(), if left >= 12 { "  EARLY" } else { "" });
            if took > 0.9 { println!("      moved {moved:?}"); }
            all.push((took, picture.saturating_sub(end).as_secs_f64()));
        }
        let mid = |mut v: Vec<f64>| { v.sort_by(f64::total_cmp); (v[v.len() / 2], v[v.len() * 9 / 10], v.iter().sum::<f64>() / v.len() as f64) };
        println!("TOTAL {} actions, early {early} (then {then_early}); middle, slowest tenth, mean: then {:.2?} now {:.2?}", all.len(), mid(all.iter().map(|a| a.1).collect()), mid(all.iter().map(|a| a.0).collect()));
    }
}
