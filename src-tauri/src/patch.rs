//! Finds a small piece of a picture again in a larger one, such as a button that keeps coming back. Pixels are four
//! bytes each: blue, green, red and one that is not used.

pub struct Patch { wide: usize, high: usize, pixels: Vec<u8>, probes: Vec<usize> }

fn close(a: &[u8], b: &[u8], by: i32) -> bool {
    (0..3).all(|c| (a[c] as i32 - b[c] as i32).abs() <= by)
}

impl Patch {
    /// None if there is nothing to recognise in it, such as a piece of an empty background.
    pub fn new(pixels: Vec<u8>, wide: usize, high: usize) -> Option<Self> {
        let at = |n: usize| &pixels[n * 4..n * 4 + 4];
        let count = wide * high;
        // The colour most of it has.
        let ground = (0..count).step_by(3).max_by_key(|n| (0..count).step_by(3).filter(|m| close(at(*n), at(*m), 8)).count())?;
        let marks: Vec<usize> = (0..count).filter(|n| !close(at(*n), at(ground), 60)).collect();
        if marks.len() < count / 25 { return None; }
        // What stands out is looked at first, because it is found in few places.
        let mut probes: Vec<usize> = (0..12).map(|i| marks[i * marks.len() / 12]).collect();
        probes.extend((0..12).map(|i| i * count / 12));
        Some(Patch { wide, high, pixels, probes })
    }

    /// The middle of the first place where it shows.
    pub fn find(&self, picture: &[u8], wide: usize, high: usize) -> Option<(usize, usize)> {
        if wide < self.wide || high < self.high { return None; }
        let spots: Vec<(usize, &[u8])> = self.probes.iter().map(|n| ((n / self.wide * wide + n % self.wide) * 4, &self.pixels[n * 4..n * 4 + 4])).collect();
        for y in 0..=high - self.high {
            for x in 0..=wide - self.wide {
                let start = (y * wide + x) * 4;
                if spots.iter().all(|(off, p)| close(&picture[start + off..], p, 24)) && self.matches(picture, wide, start) {
                    return Some((x + self.wide / 2, y + self.high / 2));
                }
            }
        }
        None
    }

    pub fn parts(&self) -> (usize, usize, &[u8]) { (self.wide, self.high, &self.pixels) }

    /// The same button in a window of another size.
    pub fn resized(&self, by_x: f64, by_y: f64) -> Option<Self> {
        let (wide, high) = ((self.wide as f64 * by_x).round() as usize, (self.high as f64 * by_y).round() as usize);
        if wide < 8 || high < 6 { return None; }
        Patch::new(shrink(&self.pixels, self.wide, self.high, wide, high), wide, high)
    }

    /// The middle of the place that looks most like it, for a picture that was resized and so never matches exactly.
    pub fn find_like(&self, picture: &[u8], wide: usize, high: usize) -> Option<(usize, usize)> {
        if wide < self.wide || high < self.high { return None; }
        let spot = |n: &usize| (n / self.wide * wide + n % self.wide) * 4;
        let probes: Vec<(usize, &[u8])> = self.probes.iter().map(|n| (spot(n), &self.pixels[n * 4..n * 4 + 4])).collect();
        let count = self.wide * self.high;
        let mut best = (count * 80 / 100, None);
        for y in 0..=high - self.high {
            for x in 0..=wide - self.wide {
                let start = (y * wide + x) * 4;
                let mut off = 0;
                if probes.iter().any(|(o, p)| { off += !close(&picture[start + o..], p, 70) as usize; off > 7 }) { continue; }
                let same = (0..count).filter(|n| close(&picture[start + spot(n)..], &self.pixels[n * 4..], 60)).count();
                if same > best.0 { best = (same, Some((x + self.wide / 2, y + self.high / 2))); }
            }
        }
        best.1
    }

    fn matches(&self, picture: &[u8], wide: usize, start: usize) -> bool {
        let count = self.wide * self.high;
        let same = (0..count).filter(|n| close(&picture[start + (n / self.wide * wide + n % self.wide) * 4..], &self.pixels[n * 4..], 24)).count();
        same * 100 >= count * 96
    }
}

/// A smaller copy of a picture, each pixel the average of those it stands for.
pub fn shrink(from: &[u8], wide: usize, high: usize, to_wide: usize, to_high: usize) -> Vec<u8> {
    let mut to = vec![0; to_wide * to_high * 4];
    for y in 0..to_high {
        let (top, end) = (y * high / to_high, ((y + 1) * high / to_high).max(y * high / to_high + 1).min(high));
        for x in 0..to_wide {
            let (left, stop) = (x * wide / to_wide, ((x + 1) * wide / to_wide).max(x * wide / to_wide + 1).min(wide));
            let mut sum = [0u32; 3];
            for j in top..end { for i in left..stop { for c in 0..3 { sum[c] += from[(j * wide + i) * 4 + c] as u32; } } }
            let n = ((end - top) * (stop - left)).max(1) as u32;
            for c in 0..3 { to[(y * to_wide + x) * 4 + c] = (sum[c] / n) as u8; }
        }
    }
    to
}

/// How much of two equally large pictures differs, from 0 to 1.
pub fn change(a: &[u8], b: &[u8]) -> f64 {
    let (mut all, mut other) = (0, 0);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)).step_by(2) {
        all += 1;
        other += !close(p, q, 24) as usize;
    }
    other as f64 / all.max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(to: &mut [u8], wide: usize, (x, y): (usize, usize), (w, h): (usize, usize), colour: [u8; 3]) {
        for j in y..y + h { for i in x..x + w { to[(j * wide + i) * 4..(j * wide + i) * 4 + 3].copy_from_slice(&colour); } }
    }
    /// A light button with two dark strokes, on a dark picture with stripes that look a little like it.
    fn scene(button: Option<(usize, usize)>) -> Vec<u8> {
        let mut p = vec![40u8; 400 * 300 * 4];
        for n in 0..12 { paint(&mut p, 400, (n * 30, 200), (12, 40), [230, 230, 230]); }
        if let Some((x, y)) = button {
            paint(&mut p, 400, (x, y), (60, 24), [230, 230, 230]);
            paint(&mut p, 400, (x + 18, y + 6), (6, 12), [30, 30, 90]);
            paint(&mut p, 400, (x + 34, y + 6), (10, 5), [30, 30, 90]);
        }
        p
    }
    fn cut(from: &[u8], (x, y): (usize, usize)) -> Vec<u8> {
        (y..y + 24).flat_map(|j| from[(j * 400 + x) * 4..(j * 400 + x + 60) * 4].to_vec()).collect()
    }

    #[test]
    fn a_button_is_found_wherever_it_shows() {
        let button = Patch::new(cut(&scene(Some((50, 60))), (50, 60)), 60, 24).unwrap();
        assert_eq!(button.find(&scene(Some((50, 60))), 400, 300), Some((80, 72)));
        assert_eq!(button.find(&scene(Some((333, 11))), 400, 300), Some((363, 23)));
        assert_eq!(button.find(&scene(None), 400, 300), None);
        assert!(Patch::new(cut(&scene(None), (50, 60)), 60, 24).is_none());
        assert_eq!(change(&scene(None), &scene(None)), 0.0);
        assert!(change(&scene(None), &scene(Some((50, 60)))) > 0.005);
    }

    #[test]
    fn a_button_is_found_in_a_window_of_another_size() {
        let button = Patch::new(cut(&scene(Some((50, 60))), (50, 60)), 60, 24).unwrap();
        for (wide, high) in [(280, 210), (200, 150), (332, 249)] {
            let by = wide as f64 / 400.0;
            let small = button.resized(by, by).unwrap();
            let (x, y) = small.find_like(&shrink(&scene(Some((233, 111))), 400, 300, wide, high), wide, high).unwrap();
            assert!((x as f64 - 263.0 * by).abs() < 3.0 && (y as f64 - 123.0 * by).abs() < 3.0, "{x} {y} at {by}");
            assert_eq!(small.find_like(&shrink(&scene(None), 400, 300, wide, high), wide, high), None);
        }
    }
}
