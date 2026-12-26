//! A close-up of what is around the mouse, for a model that keeps clicking a little beside a small button.
//! Its edges carry the numbers of the big picture, so a point read from it can be used as it is.
use image::{Rgb, RgbImage};

/// How much of the big picture it shows, and how many times larger.
pub const SHOWS: (f64, f64) = (160.0, 90.0);
pub const LARGER: f64 = 4.0;
/// So many clicks, each close to the one before.
const STUCK: usize = 3;

/// The latest clicks that lie close together.
#[derive(Default)]
pub struct Tries(Vec<(f64, f64)>, bool);
impl Tries {
    /// Whether these are corrections of the aim. Somebody who presses + ten times clicks one point, and somebody who
    /// misses a button tries points beside each other. True only once for a spot, as one close-up is enough.
    pub fn stuck(&mut self, x: f64, y: f64) -> bool {
        if self.0.last().is_some_and(|l| (l.0 - x).abs() > 30.0 || (l.1 - y).abs() > 20.0) { (self.0, self.1) = (vec![], false); }
        self.0.push((x, y));
        let last = &self.0[self.0.len().saturating_sub(STUCK)..];
        let now = !self.1 && last.len() == STUCK && last.windows(2).all(|w| w[0] != w[1]);
        self.1 |= now;
        now
    }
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
