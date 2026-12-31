//! Notices when a model gets nowhere, whatever it does and in whatever program: the same action from the same state again
//! and again, several actions that change nothing, or steps that undo each other. The model looks at one picture at a time
//! and cannot see that.
//!
//! Measured on 273 recorded actions in Balatro: apart from the few patches that move by themselves, a window in which
//! nothing happened is exactly the same, 53 clicks in a row.
use std::{collections::VecDeque, time::{Duration, Instant}};

/// So many times an action was tried in a state before the model is told, and before it is no longer carried out.
const TOLD: usize = 2;
const ENOUGH: usize = 5;
/// So many actions in a row changed nothing, and so many times the window came back to a state.
const NOTHING: usize = 4;
const BACK: usize = 3;
/// So many times something was opened, used and left again without a trace before it is no longer opened.
const VAIN: usize = 3;
/// Two looks of one place, such as a shop whose sign blinks, differ in no more patches than this.
const PLACE: usize = ACROSS * DOWN / 12;
/// After such a pause it may well be worth another try.
const LONG_AGO: Duration = Duration::from_secs(60);
/// So many actions are kept.
const KEPT: usize = 40;

const WIDE: usize = 960;
const HIGH: usize = 540;
/// A window is compared in square patches of this size.
const SIDE: usize = 30;
const ACROSS: usize = WIDE / SIDE;
const DOWN: usize = HIGH / SIDE;

/// What an action was, without the words that go with it. Points are parts of the picture, from 0 to 1.
#[derive(Clone, PartialEq, Debug)]
pub struct Act { pub name: String, pub at: Vec<(f64, f64)> }
impl Act {
    /// A single point may lie higher or lower on the same thing, as a model that gets no answer tries that first.
    fn like(&self, other: &Act) -> bool {
        let high = if self.at.len() == 1 { 0.12 } else { 0.035 };
        self.name == other.name && self.at.len() == other.at.len() && self.at.iter().zip(&other.at).all(|(a, b)| (a.0 - b.0).abs() < 0.035 && (a.1 - b.1).abs() < high)
    }
    /// Nearly the same points. A click that was moved further than this may be a better aim, and is never held back.
    fn same(&self, other: &Act) -> bool {
        self.like(other) && self.at.iter().zip(&other.at).all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.018)
    }
    /// Wider box for detecting 2-click toggle loops, where visual oscillation is already proven.
    fn near(&self, other: &Act) -> bool {
        let (wide, high) = if self.at.len() == 1 { (0.06, 0.18) } else { (0.035, 0.035) };
        self.name == other.name && self.at.len() == other.at.len() && self.at.iter().zip(&other.at).all(|(a, b)| (a.0 - b.0).abs() < wide && (a.1 - b.1).abs() < high)
    }
}

/// The brightness of every point is enough to compare, and takes a quarter of the room.
fn grey(picture: &[u8]) -> Vec<u8> { picture.chunks_exact(4).map(|p| ((p[0] as u16 + 2 * p[1] as u16 + p[2] as u16) / 4) as u8).collect() }
/// Which patches differ between two pictures.
fn differ(a: &[u8], b: &[u8]) -> Vec<bool> {
    if a.len() != WIDE * HIGH || b.len() != a.len() { return vec![true; ACROSS * DOWN]; }
    let mut other = vec![0usize; ACROSS * DOWN];
    for (n, (a, b)) in a.iter().zip(b).enumerate() { if a.abs_diff(*b) > 16 { other[n / WIDE / SIDE * ACROSS + n % WIDE / SIDE] += 1; } }
    other.into_iter().map(|n| n * 25 > SIDE * SIDE).collect()
}

struct Step { window: usize, act: Act, state: Vec<u8>, at: Instant }
/// How often the action about to be done was done in this state, how many actions in a row left it as it is, and how often
/// the window left it and came back.
#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub struct Seen {
    again: usize, nothing: usize, back: usize,
    /// How many of `again` were at nearly the same spot.
    spot: usize,
    /// Whether the action did something each time, so that nothing is wrong with where it is aimed.
    works: bool,
    /// How often it led somewhere else and the window came back from there unchanged, and how often of those that was
    /// another place, in which something the model did had no effect. Counted only on the way in, so that the way out is never closed.
    trips: usize, vain: usize,
    /// Whether the model was told so before. It is never stopped without that.
    told: bool,
}
impl Seen {
    pub fn enough(&self) -> bool { self.vain >= VAIN && self.told || self.trips >= ENOUGH || self.spot >= ENOUGH && !self.works }
    /// Whether a close-up of the point can help.
    pub fn aims(&self) -> bool { !(self.works && self.again >= TOLD) }
    /// What the model is told, if anything.
    pub fn words(&self, click: bool) -> String {
        const AIM: &str = "The second picture shows with a cross where the click went. If what you mean is not under the cross, your point is wrong: read it again from the first picture. If it is, ";
        const WHY: &str = "something you take for granted is wrong, or a limit is reached, such as how many things can be chosen at once. ";
        let why = if click { format!("{AIM}{WHY}") } else { format!("Perhaps {WHY}") };
        if self.vain >= TOLD { format!("You have opened this {} times, tried things there and come back, and each time everything here was exactly as before. Nothing you do there takes hold. It may be only for viewing, or this may not be the moment for it. Stop opening it: go on with something else, and come back to it only when something has changed. ", self.vain) }
        else if self.again >= TOLD && self.works { format!("You are going in a circle: this has worked {} times from exactly this state, and the window always came back to it. Your aim is right, but this way does not lead to what you want. Leave it and go on with something else. ", self.again) }
        else if self.again >= TOLD { format!("You have tried this {} times before in exactly this state, and the window always came back to it. {why}", self.again) }
        else if self.nothing >= NOTHING { format!("Your last {} actions changed nothing in this window. {why}", self.nothing) }
        else if self.back >= BACK { format!("Your steps keep undoing each other: the window came back to exactly this state {} times. {why}", self.back) }
        else { String::new() }
    }
}

/// Counts how often the model was told that it goes in circles. Words alone do not stop it: once it was told so eight times in a row and
/// went on for five minutes.
#[derive(Default)]
pub struct Circles {
    told: usize, clean: usize,
    /// What toggled something back and forth once too often. That is known only after it was done, so it is held the next time.
    due: Option<Act>,
}
impl Circles {
    /// So many times it is told, then a step is held back. So many steps without a word, and it is on its way again.
    const MOST: usize = 3;
    const FREE: usize = 6;
    /// True if the step is not to be carried out. After that it may go on, and is held again sooner.
    pub fn hold(&mut self, words: &str) -> bool {
        if words.is_empty() { self.clean += 1; if self.clean >= Self::FREE { self.told = 0; } return false; }
        (self.told, self.clean) = (self.told + 1, 0);
        if self.told < Self::MOST { return false; }
        self.told = 1;
        true
    }
    /// An action only toggled something back and forth, and the model is told so.
    pub fn toggled(&mut self, act: &Act) {
        (self.told, self.clean) = (self.told + 1, 0);
        if self.told >= Self::MOST { self.due = Some(act.clone()); }
    }
    /// True if this is the same once more after that. Anything else goes on.
    pub fn toggles(&mut self, act: &Act) -> bool {
        let held = self.due.take().is_some_and(|d| d.near(act));
        if held { self.told = 1; }
        held
    }
    /// The user said something, which may change everything.
    pub fn forget(&mut self) { *self = Self::default(); }
}

#[derive(Default)]
pub struct Rounds {
    past: VecDeque<Step>,
    /// The window and what it showed after the last action.
    after: Option<(usize, Vec<u8>)>,
    /// What moved in the last pauses, in which nothing was done.
    pauses: VecDeque<Vec<bool>>,
    /// The way in that the model was last told to leave.
    told: Option<(usize, Act)>,
}
impl Rounds {
    fn alone(&self) -> Vec<bool> { (0..ACROSS * DOWN).map(|n| self.pauses.iter().filter(|p| p[n]).count() >= 2).collect() }
    /// How many patches outside `alone` still drifted during recent idle pauses (roaming particles/shaders).
    /// Zero in any static window or one whose movement stays in fixed spots.
    fn roam(&self, alone: &[bool]) -> usize {
        if self.pauses.len() < 2 { return 0; }
        let mut counts: Vec<usize> = self.pauses.iter()
            .map(|p| p.iter().zip(alone).filter(|(d, a)| **d && !**a).count())
            .collect();
        counts.sort_unstable();
        let base = counts[counts.len() * 3 / 4];
        if base < 3 { 0 } else { (base * 3 / 2).min(18) }
    }
    fn matches(a: &[u8], b: &[u8], alone: &[bool], roam: usize) -> bool {
        differ(a, b).iter().zip(alone).filter(|(d, a)| **d && !**a).count() <= roam
    }
    /// Whether enough pauses have been observed to mask drifting scenery.
    pub fn warm(&self) -> bool { self.pauses.len() >= 2 }
    /// Whether two 960x540 BGRA glances show the same window state, ignoring patches that move by themselves.
    pub fn unchanged(&self, before: &(usize, Vec<u8>), after: &(usize, Vec<u8>)) -> bool {
        if before.0 != after.0 { return false; }
        let (a, b) = (grey(&before.1), grey(&after.1));
        let alone = self.alone();
        Self::matches(&a, &b, &alone, self.roam(&alone))
    }
    /// Looks at what a window shows right before an action, and tells what is known of doing it there.
    pub fn before(&mut self, act: &Act, window: usize, picture: &[u8]) -> Seen {
        let now = grey(picture);
        match &self.after {
            Some((w, after)) if *w == window => {
                self.pauses.push_back(differ(after, &now));
                if self.pauses.len() > 8 { self.pauses.pop_front(); }
            }
            _ => self.pauses.clear(),
        }
        // Once may be the end of what the last action did. What moves again and again moves by itself.
        let alone = self.alone();
        let roam = self.roam(&alone);
        let same: Vec<bool> = self.past.iter().map(|s| s.window == window && Self::matches(&s.state, &now, &alone, roam)).collect();
        let tried = |n: usize| same[n] && self.past[n].act.like(act);
        let fresh = (0..same.len()).rev().find(|n| tried(*n)).is_some_and(|n| self.past[n].at.elapsed() < LONG_AGO);
        let nothing = same.iter().rev().take_while(|s| **s).count();
        // Each stretch of this state before the present one is a time it was left.
        let old = &same[..same.len() - nothing];
        let back = (0..old.len()).filter(|n| old[*n] && !old.get(n + 1).copied().unwrap_or(false)).count();
        // Looking at what is somewhere is not meant to change anything.
        let looks = |a: &Act| a.name == "move";
        let nothing = if looks(act) { 0 } else { self.past.iter().rev().take(nothing).filter(|s| !looks(&s.act)).count() };
        let times: Vec<usize> = if fresh { (0..same.len()).filter(|n| tried(*n)).collect() } else { vec![] };
        let left = |n: usize| same.get(n + 1).is_some_and(|s| !s);
        let (mut trips, mut vain) = (0, 0);
        for n in times.iter().copied().filter(|n| left(*n) && !looks(act)) {
            let there = &self.past[n + 1];
            // The place known first is where the model comes from.
            let known = |state: &[u8], roam: usize| self.past.iter().position(|s| s.window == window && Self::matches(&s.state, state, &alone, roam));
            let (here, away) = ((known(&now, PLACE), known(&now, roam)), (known(&there.state, PLACE), known(&there.state, roam)));
            if there.window != window || here > away { continue; }
            let end = (n + 1..same.len()).find(|m| same[*m]).unwrap_or(same.len());
            trips += 1;
            // It was another place, and something done there had no effect. The last action there is the way back.
            let same_place = Self::matches(&self.past[n].state, &there.state, &alone, PLACE);
            let dead = |m: usize| !looks(&self.past[m].act) && Self::matches(&self.past[m].state, &self.past[m + 1].state, &alone, roam);
            if !same_place && (n + 1..end.saturating_sub(1)).any(dead) { vain += 1; }
        }
        let works = !times.is_empty() && times.iter().all(|n| left(*n));
        // What moves by itself is left out above, and that may be a clock, a balance or a counter. A light that blinks comes
        // back to a look it had. Something never seen here before is news, and the model gets on.
        let news = works && {
            let mut new = vec![true; ACROSS * DOWN];
            for s in self.past.iter().filter(|s| s.window == window) {
                let d = differ(&s.state, &now);
                if d.iter().zip(&alone).filter(|(d, a)| **d && !**a).count() <= PLACE { for (n, d) in new.iter_mut().zip(d) { *n &= d; } }
            }
            new.contains(&true)
        };
        if news { (trips, vain) = (0, 0); }
        let spot = times.iter().filter(|n| self.past[**n].act.same(act)).count();
        // Hovering over one thing after another to read its name is no attempt that failed.
        let seen = Seen { again: if news { 0 } else if looks(act) { spot.saturating_sub(1) } else { times.len() }, nothing, back: if looks(act) { 0 } else { back }, spot, works, trips, vain,
            told: self.told.as_ref().is_some_and(|(w, a)| *w == window && a.like(act)) };
        if vain >= TOLD { self.told = Some((window, act.clone())); }
        if !seen.enough() {
            self.past.push_back(Step { window, act: act.clone(), state: now, at: Instant::now() });
            if self.past.len() > KEPT { self.past.pop_front(); }
        }
        seen
    }
    /// What the window shows once the action is done. True if three actions on the same spot just toggled back and forth.
    pub fn after(&mut self, window: usize, picture: &[u8]) -> bool {
        let now = grey(picture);
        let toggled = if self.past.len() >= 3 {
            let n = self.past.len();
            let (s1, s2, s3) = (&self.past[n - 3], &self.past[n - 2], &self.past[n - 1]);
            let alone = self.alone();
            let roam = self.roam(&alone);
            let same = |a: &[u8], b: &[u8]| Self::matches(a, b, &alone, roam);
            s1.window == window && s2.window == window && s3.window == window
                && s3.act.name != "move" && s1.at.elapsed() < LONG_AGO
                && s1.act.near(&s2.act) && s2.act.near(&s3.act)
                && !same(&s2.state, &s3.state) && same(&s2.state, &now)
        } else { false };
        self.after = Some((window, now));
        toggled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A picture with bright squares of 20 points at the given patches. The first patches flicker.
    fn shows(marks: &[usize], flicker: usize) -> Vec<u8> {
        let mut p = vec![40u8; WIDE * HIGH * 4];
        let mut square = |n: usize, light: u8| for y in 0..20 { for x in 0..20 { let i = ((n / ACROSS * SIDE + y) * WIDE + n % ACROSS * SIDE + x) * 4; p[i..i + 4].fill(light); } };
        for m in marks { square(*m, 250); }
        for n in 0..4 { square(n, 60 + (flicker * 60 % 180) as u8); }
        p
    }
    fn act(name: &str, x: f64, y: f64) -> Act { Act { name: name.into(), at: vec![(x, y)] } }
    /// Does actions one after another. `then` says what the window shows after each.
    fn play(acts: &[Act], mut then: impl FnMut(usize) -> Vec<usize>) -> Vec<Seen> {
        let (mut r, mut now, mut tick) = (Rounds::default(), vec![], 0);
        acts.iter().enumerate().map(|(n, a)| {
            tick += 1;
            let seen = r.before(a, 1, &shows(&now, tick));
            if !seen.enough() { now = then(n); }
            tick += 1;
            r.after(1, &shows(&now, tick));
            seen
        }).collect()
    }

    #[test]
    fn a_toggle_is_held_the_next_time() {
        let (mut c, a, other) = (Circles::default(), act("click", 0.5, 0.5), act("click", 0.1, 0.1));
        for _ in 0..2 { assert!(!c.toggles(&a)); c.toggled(&a); }
        assert!(!c.toggles(&a));
        c.toggled(&a);
        assert!(c.toggles(&a) && !c.toggles(&a), "held once, then it may go on");
        c.toggled(&a);
        c.toggled(&a);
        assert!(!c.toggles(&other), "something else is no toggle");
    }
    #[test]
    fn going_in_circles_is_held_back_but_never_for_good() {
        let mut c = Circles::default();
        assert_eq!(["a", "a", "a", "a", "a", "a"].map(|w| c.hold(w)), [false, false, true, false, true, false]);
        c.forget();
        assert_eq!(["a", "a", "", "", "", "", "", "", "a", "a"].map(|w| c.hold(w)), [false; 10], "six good steps and all is forgotten");
        assert!(c.hold("a"));
        c.forget();
        assert!(!c.hold("a"), "the user spoke");
    }
    #[test]
    fn an_action_that_does_nothing_is_stopped_whatever_it_is() {
        for name in ["click", "press enter", "type abc", "scroll down", "drag", "steps click press a"] {
            let acts: Vec<Act> = (0..14).map(|n| act(name, 0.5, 0.5 + (n % 3) as f64 * 0.005)).collect();
            let seen = play(&acts, |_| vec![]);
            // The flicker has to be known first, which takes two pauses.
            assert!(seen[13].enough() && !seen[4].enough() && !seen[5].words(false).is_empty(), "{name}: {seen:?}");
        }
    }
    #[test]
    fn a_better_aim_is_never_held_back() {
        // A small button from 1040 to 1097 of 1600, clicked beside it at 1122 to 1128, and then on it.
        let at = |x: f64, y: f64| act("click", x / 1600.0, y / 900.0);
        let mut acts: Vec<Act> = [1122.0, 1122.0, 1122.0, 1128.0, 1128.0, 1122.0, 1128.0, 1122.0].iter().map(|x| at(*x, 742.0)).collect();
        acts.push(at(1080.0, 748.0));
        let seen = play(&acts, |_| vec![]);
        let aimed = seen.last().unwrap();
        assert!(!aimed.enough() && aimed.words(true).contains("times before"), "told, but carried out: {aimed:?}");
        // The old spot again is held back.
        acts.pop();
        acts.extend(vec![at(1122.0, 742.0); 3]);
        assert!(play(&acts, |_| vec![]).last().unwrap().enough());
    }
    #[test]
    fn a_circle_of_any_length_is_seen() {
        let acts: Vec<Act> = (0..40).map(|n| act("click", 0.1 + (n % 5) as f64 * 0.15, 0.5)).collect();
        let seen = play(&acts, |n| vec![100 + (n + 1) % 5]);
        let stopped = seen.iter().position(Seen::enough);
        assert!(stopped.is_some_and(|n| (20..35).contains(&n)) && seen.iter().any(|s| s.words(false).contains("going in a circle") && !s.enough()), "{seen:?}");
    }
    /// Opens something, tries `inside` things there that do nothing, and goes back, again and again. The place it comes from
    /// has a sign that blinks between two looks if `sign`.
    fn trips(inside: usize, rounds: usize, sign: bool, change: impl Fn(usize) -> bool) -> Vec<(String, Seen)> {
        let (mut r, mut tick, mut all, mut extra) = (Rounds::default(), 0, vec![], vec![]);
        let away: Vec<usize> = (200..290).collect();
        for n in 0..rounds {
            let home = |extra: &[usize], n: usize| { let mut h: Vec<usize> = (100..130).collect(); h.extend(extra); if sign && n % 2 == 1 { h.extend(140..160); } h };
            let mut list = vec![(act("click", 0.86, 0.79), home(&extra, n), away.clone())];
            for k in 0..inside { list.push((act("click", 0.2 + (n + k) as f64 % 6.0 * 0.1, 0.6), away.clone(), away.clone())); }
            if change(n) { extra.push(300 + n); }
            list.push((act("click", 0.5, 0.87), away.clone(), home(&extra, n + 1)));
            let last = list.len() - 1;
            for (k, (a, from, to)) in list.into_iter().enumerate() {
                tick += 1;
                let seen = r.before(&a, 1, &shows(&from, tick));
                all.push((if k == 0 { "in" } else if k == last { "out" } else { "there" }.to_string(), seen));
                if k == 0 && seen.enough() { return all; }
                tick += 1;
                r.after(1, &shows(&to, tick));
            }
        }
        all
    }
    #[test]
    fn a_place_where_nothing_takes_hold_is_closed_and_the_way_out_never() {
        for sign in [false, true] {
            let all = trips(2, 12, sign, |_| false);
            let ins: Vec<&Seen> = all.iter().filter(|a| a.0 == "in").map(|a| &a.1).collect();
            assert!(ins.last().unwrap().enough() && ins.len() <= if sign { 8 } else { 5 }, "{sign} {ins:?}");
            assert!(ins.iter().any(|s| !s.enough() && s.words(true).contains("only for viewing") && !s.aims()), "{ins:?}");
            assert!(all.iter().filter(|a| a.0 == "out").all(|a| !a.1.enough() && !a.1.words(true).contains("opened this")), "{all:?}");
        }
        // Going in and out without doing anything there may be a look at something. It takes longer until that is stopped.
        let look = trips(0, 12, false, |_| false);
        let ins = look.iter().filter(|a| a.0 == "in").count();
        assert!((6..=8).contains(&ins) && look.iter().filter(|a| a.0 == "out").all(|a| !a.1.enough()), "{ins} {look:?}");
    }
    /// A list whose first item is opened, `there` that is used, and the way back, `rounds` times.
    fn visits(there: &[(&str, Vec<usize>)], rounds: usize) -> Vec<Seen> {
        let (list, page): (Vec<usize>, Vec<usize>) = ((64..100).collect(), (200..280).collect());
        let (mut acts, mut after) = (vec![], vec![]);
        for _ in 0..rounds {
            acts.push(act("click", 0.2, 0.3)); after.push(page.clone());
            for (n, (name, more)) in there.iter().enumerate() { acts.push(act(name, 0.4 + n as f64 * 0.1, 0.6)); after.push(page.iter().chain(more).copied().collect()); }
            acts.push(act("press escape", 0.0, 0.0)); after.push(list.clone());
        }
        let mut r = Rounds::default();
        let (mut now, mut tick) = (list.clone(), 0);
        acts.iter().zip(after).map(|(a, then)| {
            tick += 1; let seen = r.before(a, 1, &shows(&now, tick));
            now = then;
            tick += 1; r.after(1, &shows(&now, tick)); seen
        }).collect()
    }
    #[test]
    fn a_locked_page_is_told_from_one_that_is_read_or_filled_in() {
        // Switches that do not move.
        let locked = visits(&[("click", vec![]), ("click", vec![])], 5);
        assert!(locked.iter().any(|s| s.words(true).contains("only for viewing")) && locked.iter().any(Seen::enough), "{locked:?}");
        // Scrolled through and closed, or a field filled in and thrown away: everything answers.
        for used in [[("scroll down", vec![300]), ("scroll down", vec![301])], [("click", vec![310]), ("type a", vec![310, 311])]] {
            let seen = visits(&used, 4);
            assert!(!seen.iter().any(|s| s.enough() || s.words(true).contains("only for viewing")), "{seen:?}");
        }
    }
    #[test]
    fn a_balance_that_goes_on_is_progress() {
        // A place is opened, something there does nothing, and back. Only a number at the edge is another one each time, and
        // it also moves while nothing is done.
        let run = |goes_on: bool| {
            let (mut r, mut tick, mut all) = (Rounds::default(), 0usize, vec![]);
            let show = |place: usize, tick: usize| {
                let mut p = shows(&(place..place + 60).collect::<Vec<_>>(), 0);
                let light = if goes_on { 20u8.wrapping_add((tick * 4) as u8) } else { 60 + (tick % 2 * 90) as u8 };
                for y in 0..28 { for x in 0..28 { let i = ((510 + y) * WIDE + 900 + x) * 4; p[i..i + 4].fill(light); } }
                p
            };
            for _ in 0..7 { for (a, from, to) in [(act("click", 0.8, 0.8), 100, 300), (act("click", 0.3, 0.6), 300, 300), (act("click", 0.5, 0.9), 300, 100)] {
                all.push(r.before(&a, 1, &show(from, tick)));
                tick += if goes_on { 1 } else { 3 };
                r.after(1, &show(to, tick));
                tick += if goes_on { 2 } else { 1 };
            } }
            all
        };
        let told = |all: &[Seen]| all.iter().any(|s| s.enough() || s.words(true).contains("only for viewing"));
        assert!(!told(&run(true)), "{:?}", run(true));
        assert!(told(&run(false)), "a light that blinks hides nothing: {:?}", run(false));
    }
    #[test]
    fn marking_things_in_one_place_is_no_visit() {
        // Rows of a list are marked and unmarked.
        let acts: Vec<Act> = (0..16).map(|n| act("click", 0.2 + (n % 4 / 2) as f64 * 0.3, 0.4)).collect();
        let seen = play(&acts, |n| [vec![200], vec![200], vec![200, 210], vec![]][n % 4].clone());
        assert!(!seen.iter().any(|s| s.words(true).contains("only for viewing")), "{seen:?}");
    }
    #[test]
    fn a_place_that_leaves_something_behind_stays_open() {
        // One more thing in the list each time.
        let all = trips(2, 12, false, |_| true);
        assert!(all.iter().filter(|a| a.0 == "in").all(|a| !a.1.enough() && a.1.words(true).is_empty()), "{all:?}");
    }
    #[test]
    fn steps_that_undo_each_other_are_told() {
        // Always another action, and the same two states.
        let acts: Vec<Act> = (0..12).map(|n| act(&format!("press {n}"), 0.5, 0.5)).collect();
        let seen = play(&acts, |n| if n % 2 == 0 { vec![200] } else { vec![] });
        assert!(seen.last().unwrap().words(false).contains("undoing") && !seen.iter().any(Seen::enough));
    }
    #[test]
    fn work_that_gets_on_is_left_alone() {
        // The same button thirty times, and a number that changes each time.
        let seen = play(&vec![act("click", 0.5, 0.5); 30], |n| vec![100 + n]);
        assert!(seen.iter().all(|s| s.words(false).is_empty()), "{seen:?}");
    }
    #[test]
    fn looking_around_is_no_failure() {
        let acts: Vec<Act> = (0..12).map(|n| act("move", 0.05 + n as f64 * 0.07, 0.5)).chain([act("click", 0.5, 0.2)]).collect();
        assert!(play(&acts, |_| vec![]).iter().all(|s| s.words(false).is_empty()));
    }
    #[test]
    fn another_window_is_another_matter() {
        let (mut r, a) = (Rounds::default(), act("click", 0.5, 0.5));
        for n in 0..20 { let w = n % 7 + 1; assert!(!r.before(&a, w, &shows(&[], 0)).enough()); r.after(w, &shows(&[], 0)); }
    }
    #[test]
    fn a_three_click_toggle_loop_is_noticed() {
        let run = |acts: &[Act], states: &[Vec<usize>]| {
            let mut r = Rounds::default();
            let mut tick = 0;
            acts.iter().enumerate().map(|(i, a)| {
                tick += 1;
                r.before(a, 1, &shows(&states[i], tick));
                tick += 1;
                r.after(1, &shows(&states[i + 1], tick))
            }).collect::<Vec<_>>()
        };
        // S0 -> S1 -> S2 (hover changed from S0!) -> S1 on the same spot.
        let toggle = [act("click", 0.40, 0.70), act("click", 0.41, 0.71), act("click", 0.40, 0.65)];
        assert_eq!(run(&toggle, &[vec![50], vec![100], vec![101], vec![100]]), [false, false, true]);
        // Wider vertical/horizontal probe on the same control still catches the toggle loop.
        let wider = [act("click", 0.388, 0.767), act("click", 0.388, 0.600), act("click", 0.406, 0.678)];
        assert_eq!(run(&wider, &[vec![50], vec![100], vec![101], vec![100]]), [false, false, true]);
        // Different preceding action does not trigger on two clicks.
        let mixed = [act("click", 0.10, 0.20), act("click", 0.40, 0.70), act("click", 0.40, 0.70)];
        assert_eq!(run(&mixed, &[vec![50], vec![100], vec![101], vec![100]]), [false, false, false]);
        // Progressive counter never triggers.
        let same = vec![act("click", 0.40, 0.70); 3];
        assert_eq!(run(&same, &[vec![50], vec![51], vec![52], vec![53]]), [false, false, false]);
        // Dead clicks are handled by dull/again, not toggle.
        assert_eq!(run(&same, &[vec![50], vec![50], vec![50], vec![50]]), [false, false, false]);
    }
    #[test]
    fn unchanged_ignores_animated_scenery() {
        let mut r = Rounds::default();
        assert!(!r.warm());
        let a = act("click", 0.5, 0.5);
        for tick in 0..3 {
            r.before(&a, 1, &shows(&[100], tick * 2));
            r.after(1, &shows(&[100], tick * 2 + 1));
        }
        assert!(r.warm());
        assert!(r.unchanged(&(1, shows(&[100], 10)), &(1, shows(&[100], 11))));
        assert!(!r.unchanged(&(1, shows(&[100], 10)), &(1, shows(&[100, 200], 11))));
        assert!(!r.unchanged(&(1, shows(&[100], 10)), &(2, shows(&[100], 10))));
    }
    #[test]
    fn roaming_particles_do_not_hide_a_cycle() {
        let with_roam = |marks: &[usize], tick: usize| {
            let mut p = vec![40u8; WIDE * HIGH * 4];
            let mut square = |n: usize, light: u8| for y in 0..20 { for x in 0..20 { let i = ((n / ACROSS * SIDE + y) * WIDE + n % ACROSS * SIDE + x) * 4; p[i..i + 4].fill(light); } };
            for m in marks { square(*m, 250); }
            for k in 0..4 { square(10 + (tick * 4 + k) % 80, 220); }
            p
        };
        let state_a: Vec<usize> = (100..130).collect();
        let state_b: Vec<usize> = (200..230).collect();
        let mut r = Rounds::default();
        let mut tick = 0;
        let acts = [
            act("click", 0.86, 0.79), act("click", 0.50, 0.87),
            act("click", 0.86, 0.79), act("click", 0.50, 0.87),
            act("click", 0.86, 0.79), act("click", 0.50, 0.87),
            act("click", 0.86, 0.79), act("click", 0.50, 0.87),
        ];
        let mut seen = Vec::new();
        for (i, a) in acts.iter().enumerate() {
            tick += 1;
            let pre = if i % 2 == 0 { &state_a } else { &state_b };
            let post = if i % 2 == 0 { &state_b } else { &state_a };
            seen.push(r.before(a, 1, &with_roam(pre, tick)));
            tick += 1;
            r.after(1, &with_roam(post, tick));
        }
        assert!(seen.iter().any(|s| {
            let w = s.words(true);
            w.contains("exactly this state") || w.contains("undoing")
        }), "{seen:?}");
    }
    #[test]
    fn single_patch_toggle_not_swallowed_by_small_drift() {
        let pic = |marks: &[usize], tick: usize| {
            let mut p = vec![40u8; WIDE * HIGH * 4];
            let mut square = |n: usize, light: u8| for y in 0..20 { for x in 0..20 { let i = ((n / ACROSS * SIDE + y) * WIDE + n % ACROSS * SIDE + x) * 4; p[i..i + 4].fill(light); } };
            for m in marks { square(*m, 250); }
            square(10 + tick % 60, 220);
            p
        };
        let mut r = Rounds::default();
        let a = act("press space", 0.5, 0.5);
        for i in 0..3 {
            r.before(&a, 1, &pic(&[], i * 2));
            r.after(1, &pic(&[], i * 2 + 1));
        }
        assert!(r.warm());
        assert_eq!(r.roam(&r.alone()), 0);
        assert!(!r.unchanged(&(1, pic(&[200], 20)), &(1, pic(&[], 20))));
        // Alternating Play/Pause toggle of a single patch must not trigger "changed nothing".
        let mut r2 = Rounds::default();
        for i in 0..6 {
            let pre = if i % 2 == 0 { &[][..] } else { &[200][..] };
            let post = if i % 2 == 0 { &[200][..] } else { &[][..] };
            let seen = r2.before(&a, 1, &pic(pre, 0));
            assert!(!seen.words(false).contains("changed nothing"), "step {i}: {seen:?}");
            r2.after(1, &pic(post, 0));
        }
    }
}
