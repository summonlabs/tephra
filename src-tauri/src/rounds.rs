//! Notices when a model goes in circles: two actions in turn that keep bringing back the same two pictures. The model
//! looks at one picture at a time and cannot see that.
use std::{collections::VecDeque, time::{Duration, Instant}};

/// So many times each picture has to come back before the model is told, and before the actions are no longer carried out.
pub const TOLD: usize = 3;
pub const ENOUGH: usize = 6;
/// After such a pause it may well be meant.
const LONG_AGO: Duration = Duration::from_secs(60);

/// What an action was, without the words that go with it.
#[derive(Clone, PartialEq, Debug)]
pub struct Act { pub name: String, pub at: Vec<(f64, f64)> }
impl Act {
    fn like(&self, other: &Act) -> bool {
        self.name == other.name && self.at.len() == other.at.len() && self.at.iter().zip(&other.at).all(|(a, b)| (a.0 - b.0).abs() <= 6.0 && (a.1 - b.1).abs() <= 6.0)
    }
}

/// How much of two pictures differs, looked at in every fourth pixel.
fn apart(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() { return 1.0; }
    let (mut all, mut other) = (0usize, 0usize);
    for (a, b) in a.chunks_exact(4).zip(b.chunks_exact(4)).step_by(4) { all += 1; other += (0..3).any(|c| a[c].abs_diff(b[c]) > 24) as usize; }
    other as f64 / all as f64
}

#[derive(Default)]
pub struct Rounds { past: VecDeque<(Act, Vec<u8>)>, again: usize, at: Option<Instant> }
impl Rounds {
    /// How often each of the two pictures has come back in a row.
    pub fn times(&self) -> usize { if self.again == 0 { 0 } else { (self.again + 2) / 2 } }
    /// Whether an action would only go on with it.
    pub fn enough(&self, next: &Act) -> bool { self.at.is_some_and(|at| at.elapsed() < LONG_AGO) && self.times() >= ENOUGH && self.past.iter().rev().take(2).any(|(a, _)| a.like(next)) }
    /// Takes note of an action that was carried out, and of what the window showed then.
    pub fn done(&mut self, act: Act, picture: Vec<u8>) {
        let n = self.past.len();
        let back = n >= 2 && {
            let ((_, one), (then, two)) = (&self.past[n - 1], &self.past[n - 2]);
            let (last, before) = (apart(&picture, one), apart(&picture, two));
            // Something has to change in between, and then change back.
            then.like(&act) && last > 0.004 && before < last * 0.4
        };
        self.again = if back { self.again + 1 } else { 0 };
        self.at = Some(Instant::now());
        self.past.push_back((act, picture));
        if self.past.len() > 2 { self.past.pop_front(); }
    }
}
