//! Tells when a window has finished showing what an action did, so that the next picture is taken then: at once for a
//! button that lights up, and later for an animation. Movement that goes on all the time, such as a drifting background,
//! does not count.
use std::time::{Duration, Instant};

/// How long an app gets that shows no reaction, or none that can be told apart.
const NONE: Duration = Duration::from_millis(700);
/// No picture is taken sooner than this after an action.
const LEAST: Duration = Duration::from_millis(300);
/// How long the picture waits at most, by how often in a row the window has not come to rest. One long animation does not
/// hurry the pictures after it, but a game whose clock runs is not waited for again and again.
pub fn limit(restless: u8) -> Duration { [Duration::from_secs(8), Duration::from_secs(3), NONE][restless.min(2) as usize] }
/// Slower movement shows only between glances that lie this far apart.
const APART: Duration = Duration::from_millis(100);

const ACROSS: usize = 32;
const DOWN: usize = 18;
/// So few patches move by themselves now and then, in a window that is otherwise calm.
const LITTLE: usize = 3;
/// Sparks and smoke move other patches every time. Measured on Balatro: up to 15 at once, where a card that is clicked
/// moves 26 to 72, and a pack that opens 458.
const SPARKS: usize = 16;
/// From here on most of the window changes, which often has a second part, such as a menu that closes and a page that opens.
const MUCH: usize = 60;
/// And from here on it is another scene.
const OTHER: usize = 200;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End { Still, Moving }

pub struct Settle {
    wide: usize,
    last: Vec<u8>,
    window: usize,
    at: Option<Instant>,
    /// For each patch, in which of the last eight glances it moved.
    moved: Vec<u8>,
    news: Option<(Instant, Instant)>,
    most: usize,
    /// How many patches moved in each of the last glances, and how many that was in the calm after the action before.
    lately: [usize; 8],
    idle: usize,
    changed: Option<Instant>,
}

impl Settle {
    pub fn new(wide: usize) -> Self {
        Settle { wide, last: vec![], window: 0, at: None, moved: vec![0; ACROSS * DOWN], news: None, most: 0, lately: [0; 8], idle: 0, changed: None }
    }
    /// For the action after this one. What was scenery then still is.
    pub fn next(&self) -> Self {
        let moved = self.moved.iter().map(|m| if m.count_ones() >= 6 { u8::MAX } else { 0 }).collect();
        // The last glances were the calm that ended the wait, or what goes on for ever where there was none.
        let mut end = self.lately; end.sort_unstable();
        Settle { moved, idle: end[5].min(SPARKS), ..Settle::new(self.wide) }
    }
    pub fn due(&self, now: Instant) -> bool { self.at.is_none_or(|at| now.duration_since(at) >= APART) }

    pub fn look(&mut self, window: usize, now: Vec<u8>, at: Instant) {
        self.at = Some(at);
        if self.last.len() == now.len() && now != self.last {
            self.changed = Some(at);
            let (w, h) = (self.wide / ACROSS, now.len() / 4 / self.wide / DOWN);
            let mut fresh = 0;
            for (n, moved) in self.moved.iter_mut().enumerate() {
                let (left, top) = (n % ACROSS * w, n / ACROSS * h);
                let other = (top..top + h).map(|y| {
                    let row = (y * self.wide + left) * 4..(y * self.wide + left + w) * 4;
                    now[row.clone()].chunks_exact(4).zip(self.last[row].chunks_exact(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 24)).count()
                }).sum::<usize>();
                let moves = other * 25 > w * h;
                // One that hardly ever rests is part of the scenery.
                if moves && moved.count_ones() < 6 { fresh += 1; }
                *moved = *moved << 1 | moves as u8;
            }
            if self.window != window { fresh = MUCH; }
            self.most = self.most.max(fresh);
            self.lately.rotate_left(1); self.lately[7] = fresh;
            // How restless the window is by itself is known from the time before, unless it now shows something else altogether.
            let by_itself = if self.most >= OTHER { SPARKS } else { (self.idle * 2).min(SPARKS) };
            if fresh > LITTLE.max(by_itself) {
                self.news = Some((self.news.map_or(at, |n| n.0), at));
            }
        } else {
            for m in &mut self.moved { *m <<= 1; }
            self.lately.rotate_left(1); self.lately[7] = 0;
        }
        (self.last, self.window) = (now, window);
    }

    /// Whether the picture can be taken, for an action that ended at `end`.
    pub fn done(&self, end: Instant, now: Instant, limit: Duration) -> Option<End> {
        let since = now.checked_duration_since(end)?;
        if since < LEAST { return None; }
        let rested = |at: Instant, need: Duration| now.duration_since(at) >= need;
        match self.news {
            // What has gone on for long pauses for longer, too.
            Some((first, last)) => {
                let least = if self.most >= MUCH { 500 } else { 150 };
                let need = Duration::from_millis(least) + last.duration_since(first).mul_f64(0.3);
                if rested(last, need.min(Duration::from_secs(1))) { return Some(End::Still); }
            }
            None if self.changed.is_some_and(|at| rested(at, Duration::from_millis(150))) || since >= NONE => return Some(End::Still),
            None => {}
        }
        (since >= limit).then_some(End::Moving)
    }
}
