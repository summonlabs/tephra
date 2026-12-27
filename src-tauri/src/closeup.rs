//! A close-up of what is around the mouse, for a model that keeps clicking a little beside a small button.
//! Its edges carry the numbers of the big picture, so a point read from it can be used as it is.
use image::{Rgb, RgbImage};

/// How much of the big picture it shows, and how many times larger. Wide enough for a button that lies 60 points beside.
pub const SHOWS: (f64, f64) = (240.0, 135.0);
pub const LARGER: f64 = 3.0;
/// So many clicks, each close to the one before.
const STUCK: usize = 3;
/// Clicks this near to each other are meant for the same thing.
const CLOSE: (f64, f64) = (60.0, 90.0);

/// The latest clicks that lie close together and did nothing where they went.
#[derive(Default)]
pub struct Tries(Vec<(f64, f64)>);
impl Tries {
    /// Whether these are corrections of the aim. Somebody who presses + ten times clicks one point, and somebody who
    /// misses a button tries points beside each other. `answered` says that something changed right there, whatever moves
    /// in the rest of the picture. After a close-up it takes as many clicks again.
    pub fn stuck(&mut self, x: f64, y: f64, answered: bool) -> bool {
        if answered { self.0.clear(); return false; }
        if self.0.last().is_some_and(|l| (l.0 - x).abs() > CLOSE.0 || (l.1 - y).abs() > CLOSE.1) { self.0.clear(); }
        self.0.push((x, y));
        let now = self.0.len() >= STUCK && self.0.iter().any(|p| *p != self.0[0]);
        if now { self.0.clear(); }
        now
    }
}

/// Whether two small pictures of a window differ right around a point, given as parts of it from 0 to 1. A spark that flies by
/// is not enough.
pub fn answered(before: &[u8], now: &[u8], wide: usize, at: (f64, f64)) -> bool {
    const AROUND: f64 = 32.0;
    if before.len() != now.len() || before.is_empty() { return true; }
    let high = before.len() / 4 / wide;
    let span = |p: f64, all: usize| ((p * all as f64 - AROUND).max(0.0) as usize).min(all)..((p * all as f64 + AROUND).max(0.0) as usize).min(all);
    let (mut all, mut other) = (0usize, 0usize);
    for y in span(at.1, high) { for x in span(at.0, wide) { let i = (y * wide + x) * 4; all += 1; other += (0..3).any(|c| before[i + c].abs_diff(now[i + c]) > 24) as usize; } }
    all == 0 || other as f64 > all as f64 * 0.06
}

/// Digits, three wide and five high, one row in three bits.
const DIGITS: [u16; 10] = [0b111_101_101_101_111, 0b010_110_010_010_111, 0b111_001_111_100_111, 0b111_001_111_001_111, 0b101_101_111_001_001,
    0b111_100_111_001_111, 0b111_100_111_101_111, 0b111_001_010_010_010, 0b111_101_111_101_111, 0b111_101_111_001_111];

fn dot(p: &mut RgbImage, x: i32, y: i32, side: i32, colour: Rgb<u8>) {
    for (i, j) in (0..side).flat_map(|i| (0..side).map(move |j| (x + i, y + j))) {
        if i >= 0 && j >= 0 && (i as u32) < p.width() && (j as u32) < p.height() { p.put_pixel(i as u32, j as u32, colour); }
    }
}
fn number(p: &mut RgbImage, x: i32, y: i32, n: i64) {
    const SIDE: i32 = 3;
    // Dark edges first, so that it can be read on any ground.
    for (grow, colour) in [(2, Rgb([0, 0, 0])), (0, Rgb([255, 0, 255]))] {
        for (k, c) in n.to_string().bytes().enumerate() {
            let shape = DIGITS[(c - b'0') as usize];
            for i in 0..15 { if shape >> (14 - i) & 1 == 1 { dot(p, x + (k as i32 * 4 + i % 3) * SIDE - grow, y + i / 3 * SIDE - grow, SIDE + 2 * grow, colour); } }
        }
    }
}
/// Marks the point that was clicked. The middle stays free, so that what is there can be seen.
pub fn cross(p: &mut RgbImage, x: f64, y: f64) {
    let (x, y) = ((x * LARGER) as i32, (y * LARGER) as i32);
    for (grow, colour) in [(2, Rgb([0, 0, 0])), (0, Rgb([0, 255, 0]))] {
        for n in 8..34 { for (i, j) in [(n, 0), (-n, 0), (0, n), (0, -n)] { dot(p, x + i - 1 - grow, y + j - 1 - grow, 3 + 2 * grow, colour); } }
    }
}
/// Marks every 20 points across and every 10 down. `left` and `top` are where the close-up begins in the big picture.
pub fn rule(p: &mut RgbImage, left: f64, top: f64) {
    let marks = |from: f64, shows: f64, step: i64| { let first = (from / step as f64).ceil() as i64 * step; (first..(from + shows) as i64 + 1).step_by(step as usize) };
    let pink = Rgb([255, 0, 255]);
    for v in marks(left, SHOWS.0, 20) { let x = ((v as f64 - left) * LARGER) as i32; for y in 0..8 { dot(p, x - 1, y, 2, pink); } number(p, x + 4, 3, v); }
    for v in marks(top, SHOWS.1, 10) { let y = ((v as f64 - top) * LARGER) as i32; for x in 0..8 { dot(p, x, y - 1, 2, pink); } if y > 24 { number(p, 13, y - 7, v); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn misses_beside_a_button_bring_a_close_up() {
        // What a model really clicked for a button at 860, 693.
        let mut t = Tries::default();
        let seen: Vec<bool> = [745.0, 710.0, 690.0, 760.0, 720.0, 780.0].iter().map(|y| t.stuck(805.0, *y, false)).collect();
        assert_eq!(seen, [false, false, true, false, false, true]);
        // One that did something ends it, as do clicks on one point and on things that lie apart.
        let mut t = Tries::default();
        assert!(!t.stuck(100.0, 100.0, false) && !t.stuck(110.0, 100.0, false) && !t.stuck(120.0, 100.0, true) && !t.stuck(130.0, 100.0, false));
        let mut t = Tries::default();
        assert!((0..12).all(|_| !t.stuck(300.0, 200.0, false)) && (0..8).all(|n| !t.stuck(500.0 + n as f64 * 95.0, 600.0, false)));
    }
    #[test]
    fn sparks_elsewhere_are_no_answer() {
        let shows = |marks: &[(usize, usize, usize)]| { let mut p = vec![30u8; 960 * 540 * 4]; for (x, y, side) in marks { for j in *y..y + side { for i in *x..x + side { p[(j * 960 + i) * 4..][..3].fill(220); } } } p };
        let (still, sparks) = (shows(&[]), shows(&[(100, 100, 12), (700, 60, 12), (300, 420, 12), (490, 280, 8)]));
        assert!(!answered(&still, &sparks, 960, (0.5, 0.5)), "one small spark near the point too");
        assert!(answered(&still, &shows(&[(470, 260, 30)]), 960, (0.5, 0.5)), "a card that is lifted there");
    }
}
