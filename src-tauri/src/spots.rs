//! Tells a model what its clicks did: at which of the places it clicked the screen now looks different from its last
//! picture. Only what is on the screen counts, not what the click was for.

/// The place itself, where a small box gets its tick, and what surrounds it, such as a card that is lifted.
const PLACE: (usize, usize) = (24, 24);
const AROUND: (usize, usize) = (64, 128);
/// Measured on Balatro: a card that goes up or down changes more than this of its surroundings in 96 of 100 cases, and one
/// that was not touched does in 3.
const MUCH: f64 = 0.15;
/// A tick or a new border is thin, so less is enough at the place itself.
const TICK: f64 = 0.08;
const NOTHING: f64 = 0.02;
/// Where this much of the whole picture is new, every place has changed, and saying so is no help.
const SCENE: f64 = 0.5;

fn part(a: &[u8], b: &[u8], wide: usize, (x, y): (f64, f64), (w, h): (usize, usize)) -> f64 {
    let high = a.len() / 4 / wide;
    let (x, y) = ((x.max(0.0) as usize).min(wide - 1), (y.max(0.0) as usize).min(high - 1));
    let (columns, rows) = (x.saturating_sub(w / 2)..(x + w / 2).min(wide), y.saturating_sub(h / 2)..(y + h / 2).min(high));
    let all = columns.len() * rows.len();
    let other = rows.flat_map(|j| columns.clone().map(move |i| (j * wide + i) * 4)).filter(|&n| (0..3).any(|c| a[n + c].abs_diff(b[n + c]) > 40)).count();
    other as f64 / all.max(1) as f64
}

/// `before` and `now` are the whole screen, four bytes a pixel, `wide` pixels across. Places go by their numbers: repeating
/// what the model believes is there would confirm a mistake.
pub fn report(before: &[u8], now: &[u8], wide: usize, clicks: &[(f64, f64)]) -> String {
    if clicks.is_empty() || wide == 0 || before.is_empty() || before.len() != now.len() { return String::new(); }
    let pixels = before.len() / 4;
    let new = (0..pixels).step_by(97).filter(|n| (0..3).any(|c| before[n * 4 + c].abs_diff(now[n * 4 + c]) > 40)).count();
    if new as f64 > (pixels / 97) as f64 * SCENE { return String::new(); }
    let mut lists: [Vec<String>; 3] = Default::default();
    for (n, (x, y)) in clicks.iter().enumerate() {
        // A place that was clicked twice is named once.
        if clicks[..n].iter().any(|(p, q)| (x - p).abs() < 12.0 && (y - q).abs() < 12.0) { continue; }
        let (place, around) = (part(before, now, wide, (*x, *y), PLACE), part(before, now, wide, (*x, *y), AROUND));
        let list = if around > MUCH || place > TICK { 0 } else if around > NOTHING || place > 0.0 { 1 } else { 2 };
        lists[list].push(format!("({x:.0}, {y:.0})"));
    }
    let said: Vec<String> = ["changed at", "changed a little at", "did not change at"].iter().zip(&lists).filter(|(_, l)| !l.is_empty()).map(|(how, l)| format!("{how} {}", l.join(", "))).collect();
    format!("Compared with your last picture, the screen {}. ", said.join("; it "))
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: usize = 400;
    fn fill(p: &mut [u8], left: usize, top: usize, w: usize, h: usize, to: u8) { for y in top..top + h { for x in left..left + w { p[(y * W + x) * 4..][..3].fill(to); } } }
    #[test]
    fn names_each_place_once() {
        let before = vec![90u8; W * 300 * 4];
        let mut now = before.clone();
        fill(&mut now, 70, 60, 60, 80, 200); // a card
        fill(&mut now, 196, 96, 9, 9, 200); // a tick
        let clicks = [(100.0, 100.0), (200.0, 100.0), (300.0, 100.0), (103.0, 100.0)];
        assert_eq!(report(&before, &now, W, &clicks), "Compared with your last picture, the screen changed at (100, 100), (200, 100); it did not change at (300, 100). ");
    }
    #[test]
    fn says_nothing_about_a_new_scene_or_the_edge() {
        let before = vec![90u8; W * 300 * 4];
        assert_eq!(report(&before, &vec![200u8; W * 300 * 4], W, &[(5.0, 5.0)]), "");
        assert!(report(&before, &before, W, &[(9999.0, -4.0)]).contains("did not change at (9999"));
        assert_eq!(report(&before, &before, W, &[]), "");
    }
}
