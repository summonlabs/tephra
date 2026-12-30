//! Tells when a window has finished showing what an action did, so that the next picture is taken then: at once for a
//! button that lights up, and later for an animation. Movement that goes on all the time, such as a drifting background,
//! does not count.
use std::time::{Duration, Instant};

/// How long an app gets that shows no reaction, or none that can be told apart.
const NONE: Duration = Duration::from_millis(400);
/// No picture is taken sooner than this after an action.
const LEAST: Duration = Duration::from_millis(140);
/// How long the picture waits at most, by how often in a row the window has not come to rest. One long animation does not
/// hurry the pictures after it, but a game whose clock runs is not waited for again and again.
pub fn limit(restless: u8) -> Duration { [Duration::from_millis(2500), Duration::from_secs(1), Duration::from_millis(350)][restless.min(2) as usize] }
/// Slower movement shows only between glances that lie this far apart. An even beat would fall on every other frame of a game and show
/// only one of the two looks it flickers between, and the other one much later, as if it were news. 84 ms are five frames of sixty.
const APART: [Duration; 3] = [Duration::from_millis(84), Duration::from_millis(101), Duration::from_millis(91)];

const ACROSS: usize = 32;
const DOWN: usize = 18;
/// So few patches move by themselves now and then, in a window that is otherwise calm.
const LITTLE: usize = 3;
/// So many glances back a patch may have looked the same. What comes back to a look it had a moment ago flickers in its place, such as
/// a cursor or a game that draws the lines of an old screen. STONKS-9800 does so in every frame, and was never seen at rest.
const BACK: usize = 9;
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
    /// The glances before the last one, newest first.
    before: Vec<Vec<u8>>,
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
    /// How many glances in a row showed nothing new.
    calm: usize,
    looks: usize,
    /// The patches that were news last, and what was known before that.
    undo: Option<(Vec<usize>, Option<(Instant, Instant)>, Option<Instant>, usize)>,
}

impl Settle {
    pub fn new(wide: usize) -> Self {
        Settle { wide, last: vec![], before: vec![], window: 0, at: None, moved: vec![0; ACROSS * DOWN], news: None, most: 0, lately: [0; 8], idle: 0, changed: None, calm: 0, looks: 0, undo: None }
    }
    /// For the action after this one. What was scenery then still is.
    pub fn next(&self) -> Self {
        let moved = self.moved.iter().map(|m| if m.count_ones() >= 6 { u8::MAX } else { 0 }).collect();
        // The last glances were the calm that ended the wait, or what goes on for ever where there was none.
        let mut end = self.lately; end.sort_unstable();
        let mut before = self.before.clone();
        if !self.last.is_empty() { before.insert(0, self.last.clone()); before.truncate(BACK - 1); }
        Settle { moved, idle: end[5].min(SPARKS), before, ..Settle::new(self.wide) }
    }
    /// How much moved in the last glance that was not scenery.
    #[cfg(all(test, feature = "trace"))]
    pub fn fresh(&self) -> usize { self.lately[7] }
    /// The glances since the last thing that was new, newest first. What differs between them moves or flickers by itself.
    pub fn rested(&self) -> impl Iterator<Item = &Vec<u8>> { std::iter::once(&self.last).chain(&self.before).take(if self.calm == 0 { 0 } else { self.calm + 1 }) }
    pub fn due(&self, now: Instant) -> bool { self.at.is_none_or(|at| now.duration_since(at) >= APART[self.looks % APART.len()]) }

    pub fn look(&mut self, window: usize, now: Vec<u8>, at: Instant) {
        self.at = Some(at);
        self.looks += 1;
        if self.last.is_empty() {
            (self.last, self.window) = (now, window);
            return;
        }
        if self.last.len() == now.len() && now != self.last {
            let (w, h) = (self.wide / ACROSS, now.len() / 4 / self.wide / DOWN);
            let (mut fresh, mut new, mut back) = (0, vec![], 0);
            for (n, moved) in self.moved.iter_mut().enumerate() {
                let (left, top) = (n % ACROSS * w, n / ACROSS * h);
                let unlike = |then: &[u8]| (top..top + h).map(|y| {
                    let row = (y * self.wide + left) * 4..(y * self.wide + left + w) * 4;
                    now[row.clone()].chunks_exact(4).zip(then[row].chunks_exact(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 24)).count()
                }).sum::<usize>() * 25 > w * h;
                let other = unlike(&self.last);
                let moves = other && self.before.iter().all(|b| b.len() != now.len() || unlike(b));
                if other && !moves && self.undo.as_ref().is_some_and(|u| u.0.binary_search(&n).is_ok()) { back += 1; }
                // One that hardly ever rests is part of the scenery.
                if moves && moved.count_ones() < 6 { fresh += 1; new.push(n); }
                *moved = *moved << 1 | moves as u8;
            }
            if self.window != window { fresh = MUCH; }
            self.calm = if fresh > 0 { 0 } else { self.calm + 1 };
            // What was news a glance ago and looks as before again only flickers. It was caught in its other look for the first time.
            if self.undo.as_ref().is_some_and(|u| back * 10 >= u.0.len() * 7) {
                if let Some((_, news, changed, most)) = self.undo.take() { (self.news, self.changed, self.most) = (news, changed, most); }
            }
            let known = (self.news, self.changed, self.most);
            self.most = self.most.max(fresh);
            self.lately.rotate_left(1); self.lately[7] = fresh;
            // How restless the window is by itself is known from the time before, unless it now shows something else altogether.
            let by_itself = if self.most >= OTHER { SPARKS } else { (self.idle * 2).min(SPARKS) };
            let quiet_window = self.idle == 0 && !self.moved.iter().any(|m| m.count_ones() >= 6);
            if (quiet_window && !self.before.contains(&now)) || fresh > by_itself {
                self.changed = Some(at);
            }
            if fresh > LITTLE.max(by_itself) {
                self.news = Some((self.news.map_or(at, |n| n.0), at));
                self.undo = Some((new, known.0, known.1, known.2));
            }
        } else {
            for m in &mut self.moved { *m <<= 1; }
            self.calm += 1;
            self.lately.rotate_left(1); self.lately[7] = 0;
        }
        self.before.insert(0, std::mem::replace(&mut self.last, now));
        self.before.truncate(BACK - 1);
        self.window = window;
    }

    /// Whether the picture can be taken, for an action that ended at `end`.
    pub fn done(&self, end: Instant, now: Instant, limit: Duration) -> Option<End> {
        let since = now.checked_duration_since(end)?;
        if since < LEAST { return None; }
        let rested = |at: Instant, need: Duration| now.duration_since(at) >= need;
        match self.news {
            // What has gone on for long pauses for longer, too.
            Some((first, last)) => {
                let least = if self.most >= MUCH { 350 } else { 150 };
                let need = Duration::from_millis(least) + last.duration_since(first).mul_f64(0.3);
                if rested(last, need.min(Duration::from_secs(1))) { return Some(End::Still); }
            }
            None if self.changed.is_some_and(|at| rested(at, Duration::from_millis(150))) || since >= NONE => return Some(End::Still),
            None => {}
        }
        (since >= limit).then_some(End::Moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(patch: Option<usize>, val: u8) -> Vec<u8> {
        let (wide, high) = (ACROSS * 2, DOWN * 2);
        let mut p = vec![40u8; wide * high * 4];
        if let Some(n) = patch {
            let (left, top) = (n % ACROSS * 2, n / ACROSS * 2);
            for y in top..top + 2 {
                for x in left..left + 2 {
                    let i = (y * wide + x) * 4;
                    p[i..i + 4].fill(val);
                }
            }
        }
        p
    }

    #[test]
    fn pre_action_baseline_and_scenery_changed() {
        let wide = ACROSS * 2;
        let t0 = Instant::now();
        // Static window: pre-action seed frame + small change completes at LEAST (300ms).
        let mut s = Settle::new(wide);
        s.look(1, frame(None, 0), t0);
        s.look(1, frame(Some(10), 220), t0 + Duration::from_millis(100));
        assert_eq!(s.done(t0, t0 + Duration::from_millis(300), Duration::from_secs(8)), Some(End::Still));

        // Static window: pre-action seed frame + no change waits until NONE (700ms).
        let mut s = Settle::new(wide);
        s.look(1, frame(None, 0), t0);
        s.look(1, frame(None, 0), t0 + Duration::from_millis(100));
        assert_eq!(s.done(t0, t0 + Duration::from_millis(300), Duration::from_secs(8)), None);
        assert_eq!(s.done(t0, t0 + Duration::from_millis(700), Duration::from_secs(8)), Some(End::Still));

        // Animated window: scenery-only change does not trigger the 150ms quiet shortcut.
        let mut s = Settle::new(wide);
        s.look(1, frame(Some(0), 60), t0);
        for i in 1..=8 {
            let v = if i % 2 == 0 { 60 } else { 220 };
            s.look(1, frame(Some(0), v), t0 + Duration::from_millis(i * 100));
        }
        let mut s = s.next();
        let t1 = t0 + Duration::from_secs(1);
        s.look(1, frame(Some(0), 60), t1);
        s.look(1, frame(Some(0), 220), t1 + Duration::from_millis(100));
        assert_eq!(s.done(t1, t1 + Duration::from_millis(300), Duration::from_secs(8)), None);
        assert_eq!(s.done(t1, t1 + Duration::from_millis(700), Duration::from_secs(8)), Some(End::Still));
    }

    /// A game that draws every other frame in slightly other colors was waited for until the limit after every click.
    #[test]
    fn what_flickers_in_its_place_is_at_rest() {
        let (t0, wide) = (Instant::now(), ACROSS * 2);
        let ms = Duration::from_millis;
        let screen = |shade: u8, odd: bool| { let mut p = vec![shade; wide * DOWN * 2 * 4]; if odd { for i in p.chunks_exact_mut(12) { i[0] = shade + 60; } } p };
        let ends = |looks: &dyn Fn(u64) -> Vec<u8>| {
            let mut s = Settle::new(wide);
            s.look(1, screen(20, false), t0);
            (1..=25).map(|n| n * 100).find(|n| { s.look(1, looks(*n), t0 + ms(*n)); s.done(t0, t0 + ms(*n), limit(0)).is_some() })
        };
        // Another page, whose colors change from glance to glance without a pattern in time.
        let flips = |n: u64| (n / 100 * 7 / 3) % 2 == 0;
        assert!(ends(&|n| screen(120, flips(n))).unwrap() <= 900, "the page is there, only its colors flicker");
        // The other look is caught for the first time only after a while: that is no news, and nothing is waited for anew.
        assert!(ends(&|n| screen(120, n == 400)).unwrap() <= 600);
        // One that shows something else every time is waited for as before.
        assert!(ends(&|n| screen((n / 100 * 28 % 252) as u8, false)).unwrap() > 900);
    }
}
