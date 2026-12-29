//! Finds what a key press changed in a window where other things move by themselves. A model looks for the change it expects,
//! and misses a small one elsewhere: the barrel of a gun that turns, while it waits for the gun to move.

/// Pictures are compared in squares of this many pixels.
const SIDE: usize = 12;
/// More squares than this, of 3600, is a new scene, which nobody misses.
const SMALL: usize = 72;

/// Which squares differ. `least` is how much a colour has to differ, and `count` how many pixels have to.
fn squares(a: &[u8], b: &[u8], wide: usize, least: u8, count: usize) -> Vec<bool> {
    let (across, down) = (wide / SIDE, a.len() / 4 / wide / SIDE);
    (0..across * down).map(|s| {
        let (x, y) = (s % across * SIDE, s / across * SIDE);
        (0..SIDE * SIDE).filter(|n| { let p = ((y + n / SIDE) * wide + x + n % SIDE) * 4; (0..3).any(|c| a[p + c].abs_diff(b[p + c]) > least) }).count() >= count
    }).collect()
}
fn grown(from: &[bool], across: usize, by: usize) -> Vec<bool> {
    let down = from.len() / across;
    (0..from.len()).map(|s| {
        let (x, y) = (s % across, s / across);
        (y.saturating_sub(by)..(y + by + 1).min(down)).any(|j| (x.saturating_sub(by)..(x + by + 1).min(across)).any(|i| from[j * across + i]))
    }).collect()
}

/// What moves in a window without anybody doing something, as far as it was seen.
#[derive(Default)]
pub struct Stirs { window: usize, moves: Vec<bool>, looks: usize }
impl Stirs {
    /// Two pictures of a window between which nothing was done to it.
    pub fn watch(&mut self, window: usize, a: &[u8], b: &[u8], wide: usize) {
        if a.len() != b.len() || a.is_empty() { return; }
        let new = squares(a, b, wide, 40, 2);
        if self.window != window || self.moves.len() != new.len() { *self = Stirs { window, moves: vec![false; new.len()], looks: 0 }; }
        for (m, n) in self.moves.iter_mut().zip(new) { *m |= n; }
        self.looks += 1;
    }
    /// It takes a few looks to know what moves in a window.
    pub fn knows(&self, window: usize) -> bool { self.window == window && self.looks >= 4 }
    /// Another scene has other things that move.
    pub fn forget(&mut self) { *self = Stirs::default(); }

    /// Where the window changed beyond that, as the middle and the size of each place. None if it is a new scene.
    pub fn effect(&self, before: &[u8], now: &[u8], wide: usize) -> Option<Vec<[usize; 4]>> {
        if before.len() != now.len() || before.is_empty() { return None; }
        let across = wide / SIDE;
        let changed = squares(before, now, wide, 40, 3);
        if changed.iter().filter(|c| **c).count() > changed.len() / 3 { return None; }
        let still = if self.moves.len() == changed.len() { grown(&self.moves, across, 2) } else { vec![false; changed.len()] };
        let mut left: Vec<bool> = changed.iter().zip(still).map(|(c, s)| *c && !s).collect();
        if left.iter().filter(|c| **c).count() > SMALL { return None; }
        let mut places = vec![];
        while let Some(first) = left.iter().position(|c| *c) {
            let (mut open, mut b) = (vec![first], [usize::MAX, usize::MAX, 0, 0]);
            left[first] = false;
            while let Some(s) = open.pop() {
                let (x, y) = (s % across, s / across);
                b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                // Squares with a gap of one between them are one place.
                for j in y.saturating_sub(2)..(y + 3).min(left.len() / across) { for i in x.saturating_sub(2)..(x + 3).min(across) {
                    if std::mem::take(&mut left[j * across + i]) { open.push(j * across + i); }
                } }
            }
            places.push([(b[0] + b[2] + 1) * SIDE / 2, (b[1] + b[3] + 1) * SIDE / 2, (b[2] - b[0] + 1) * SIDE, (b[3] - b[1] + 1) * SIDE]);
        }
        Some(places)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: usize = 960;
    fn scene(wheel: usize, barrel: usize) -> Vec<u8> {
        let mut p = vec![30u8; W * 540 * 4];
        let mut dot = |x: usize, y: usize| p[(y * W + x) * 4..][..3].fill(200);
        for n in 0..40 { dot(300 + (n + wheel) % 40, 300 + n / 4); dot(700 + (n * 3 + wheel) % 50, 420); }
        for n in 0..12 { if barrel == 0 { dot(484 + n / 2, 52 + n); } else { dot(484 + n, 50); dot(484 + n, 51); } }
        p
    }
    #[test]
    fn a_small_change_is_found_among_things_that_move() {
        let mut s = Stirs::default();
        assert!(!s.knows(7));
        for n in 0..4 { s.watch(7, &scene(n * 9, 0), &scene(n * 9 + 9, 0), W); }
        assert!(s.knows(7) && !s.knows(8));
        let places = s.effect(&scene(1, 0), &scene(20, 1), W).unwrap();
        assert_eq!(places.len(), 1, "{places:?}");
        assert!(places[0][0].abs_diff(488) < 14 && places[0][1].abs_diff(54) < 14, "{places:?}");
        // At its limit it no longer turns, and what moves by itself is not taken for an answer.
        assert_eq!(s.effect(&scene(20, 1), &scene(33, 1), W), Some(vec![]));
        assert_eq!(s.effect(&scene(0, 0), &vec![250; W * 540 * 4], W), None, "a new scene");
        assert_eq!(s.effect(&scene(0, 0), &[], W), None);
    }
}
