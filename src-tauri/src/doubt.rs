//! What cannot be taken back is not done on half a sentence. On 2027-01-01 "Wait, wait ... Just delete. Just close the window" was taken for a
//! yes. Somebody who gives a plain order is not asked: only words that hold back or break off are in doubt.
use std::time::Duration;

/// Words this old no longer speak of what is done now.
pub const FRESH: Duration = Duration::from_secs(45);

fn words(said: &str) -> Vec<String> { said.to_lowercase().replace('\u{2019}', "'").split(|c: char| !c.is_alphanumeric() && c != '\'').map(String::from).filter(|w| !w.is_empty()).collect() }

/// Whether a click or key throws something away or writes over it: "Don't Save", "Replace" in the question about a file.
pub fn loses(what: &str) -> bool {
    let all = words(what);
    let has = |w: &str| all.iter().any(|a| a == w);
    (["don't", "dont", "without"].iter().any(|n| has(n)) && ["save", "saving"].iter().any(|s| has(s))) || has("discard") || has("overwrite") || has("replace") && !["find", "text", "all", "tab", "field", "with"].iter().any(|n| has(n))
}

/// Why these words are no clear order, or nothing if they are.
pub fn unclear(said: &str) -> Option<&'static str> {
    const ENDS: &[&str] = &["the", "a", "an", "to", "and", "or", "but", "of", "for", "with", "my", "your", "just", "can", "could", "would", "if", "because", "so", "like", "um", "uh"];
    let all = words(said);
    let (w, last) = (|n: usize| all.get(n).map_or("", String::as_str), all.last()?.as_str());
    for (n, one) in all.iter().enumerate() {
        let next = w(n + 1);
        if match one.as_str() {
            // "Wait until it is loaded" is an order.
            "wait" => !["until", "till", "for"].contains(&next),
            "stop" => all.len() <= 3 || next == "stop" || n == 0 && said.to_lowercase().trim_start_matches("stop").starts_with(['.', ',', '!']),
            "hold" | "hang" => next == "on",
            "never" => next == "mind",
            "not" => next == "yet",
            "don't" | "dont" => ["send", "delete", "do", "post", "submit", "replace", "remove", "close", "discard", "overwrite"].contains(&next),
            _ => false,
        } { return Some("hold back"); }
    }
    if all.len() <= 2 && ["no", "nope"].contains(&w(0)) { return Some("hold back"); }
    (ENDS.contains(&last) || said.trim_end().ends_with(['\u{2026}', ',']) || said.trim_end().ends_with("...")).then_some("break off")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_that_hold_back_or_break_off_are_no_order() {
        for (said, why) in [("Wait, wait, wait, wait. Just delete. Just close the window.", "hold back"), ("No.", "hold back"), ("No, don't delete it.", "hold back"), ("Hold on, that's the wrong one", "hold back"), ("Stop.", "hold back"), ("Never mind", "hold back"), ("Not yet", "hold back"),
            ("You can.", "break off"), ("And then send it to the", "break off"), ("Close it, but", "break off")] { assert_eq!(unclear(said), Some(why), "{said}"); }
    }
    #[test]
    fn a_plain_order_is_not_asked_about() {
        for said in ["Delete this Excel file and don't save it.", "Send Tom a mail that I come at five.", "Yes.", "Just say check the logs again.", "Close it without saving.", "No, send it to Anna instead.", "Wait until it is loaded, then send it.", "Stop the music and send the mail to Tom.", "Replace the old one.", "", "Thank you."] { assert_eq!(unclear(said), None, "{said}"); }
    }
    #[test]
    fn what_loses_something_is_known_by_its_name() {
        for w in ["Don't Save", "Don\u{2019}t save button", "Close without saving", "Discard changes", "Replace", "Replace the file in the destination", "Overwrite"] { assert!(loses(w), "{w}"); }
        for w in ["Save", "Find and Replace", "Replace tab", "Replace with field", "Save as", "Close", ""] { assert!(!loses(w), "{w}"); }
    }
}
