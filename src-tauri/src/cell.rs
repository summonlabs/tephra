//! Which cell of a sheet a click is meant for, by its own words. A few pixels too high, "cell A5 below March" hit A4, and "April" took the
//! place of March.

/// The column and the row of an address such as B6 or $B$6, counted from 1. None for a word that is none, or lies outside every sheet.
pub fn address(word: &str) -> Option<(u32, u32)> {
    let word = word.replace('$', "");
    let at = word.find(|c: char| c.is_ascii_digit()).filter(|n| (1..=3).contains(n))?;
    let (letters, digits) = word.split_at(at);
    if !letters.chars().all(|c| c.is_ascii_alphabetic()) || digits.len() > 7 || digits.starts_with('0') { return None; }
    let (column, row) = (letters.bytes().fold(0, |n, b| n * 26 + (b.to_ascii_uppercase() - b'A') as u32 + 1), digits.parse().ok()?);
    (column <= 16_384 && row <= 1_048_576).then_some((column, row))
}
/// The one cell that the words of a click name. None if they name none, several, a range, or only say where it lies ("the cell below A4").
pub fn named(what: &str) -> Option<String> {
    // Of these the point may well lie in the cell beside it, or over it.
    const ELSEWHERE: [&str; 13] = ["handle", "corner", "edge", "border", "chart", "graph", "picture", "image", "shape", "range", "cells", "key", "box"];
    const BESIDE: [&str; 9] = ["below", "under", "beneath", "above", "beside", "near", "after", "before", "of"];
    const CELL: [&str; 5] = ["cell", "zelle", "cellule", "celda", "cella"];
    let words: Vec<&str> = what.split(|c: char| !c.is_alphanumeric() && c != '$').filter(|w| !w.is_empty()).collect();
    let low: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    if low.iter().any(|w| ELSEWHERE.contains(&w.as_str())) { return None; }
    let mut all: Vec<usize> = (0..words.len()).filter(|n| address(words[*n]).is_some()).collect();
    let said = |n: usize| n > 0 && CELL.contains(&low[n - 1].as_str()) || low.get(n + 1).is_some_and(|w| CELL.contains(&w.as_str()));
    // "cell B2 Q4 results" names one cell, and what it holds.
    if all.iter().any(|n| said(*n)) { all.retain(|n| said(*n)); }
    let [one] = all[..] else { return None };
    let word = words[one];
    // "cell" may stand between: "below cell A4".
    let before = if one > 0 && CELL.contains(&low[one - 1].as_str()) { one - 1 } else { one };
    let beside = |n: usize| BESIDE.contains(&low[n].as_str()) || low[n] == "to" && n > 0 && ["next", "close", "adjacent"].contains(&low[n - 1].as_str());
    if before > 0 && beside(before - 1) { return None; }
    // A1:B5 has two, but A5:9 and A5-9 have one.
    let rest = &what[what.find(word)? + word.len()..];
    let mut next = rest.chars();
    if next.next().is_some_and(|c| [':', '-', '\u{2013}'].contains(&c)) && next.next().is_some_and(char::is_alphanumeric) { return None; }
    let plain = word.replace('$', "").to_uppercase();
    // Q4 results and H1 titles are written much as a cell is. Alone, or as "cell Q4", it is one.
    if !said(one) && words.len() > 1 && (word.starts_with(|c: char| c.is_ascii_lowercase()) || ["Q1", "Q2", "Q3", "Q4", "H1", "H2"].contains(&plain.as_str())) { return None; }
    Some(plain)
}
/// Whether the cell with this address can be the one that is meant. What stands in it may look like an address as well: "Q4 results".
pub fn fits(meant: &str, here: &str, holds: &str) -> bool {
    address(meant) == address(here) || holds.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case(meant))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_a_column_and_a_row_of_a_sheet() {
        assert_eq!((address("A5"), address("$B$12"), address("aa1"), address("XFD1048576")), (Some((1, 5)), Some((2, 12)), Some((27, 1)), Some((16_384, 1_048_576))));
        for word in ["A0", "XFE1", "A1048577", "B2B", "MARCH5", "5", "A", "", "Ä5", "A5x", "A1B"] { assert_eq!(address(word), None, "{word}"); }
    }
    #[test]
    fn the_words_of_a_click_name_a_cell() {
        for (what, cell) in [("cell A5 below March", "A5"), ("cell B6 total", "B6"), ("B12", "B12"), ("A5", "A5"), ("b6", "B6"), ("B4 March value", "B4"), ("cell $C$7", "C7"), ("the A5 cell", "A5"), ("cell A5: April", "A5"),
            ("cell Q4", "Q4"), ("Q4", "Q4"), ("Sheet1!D9", "D9"), ("cell B2 Q4 results", "B2"), ("cell A6 (below A5)", "A6"), ("empty cell a5", "A5"), ("cell A5, under March", "A5"), ("go to cell A5", "A5"), ("cell B6 total formula", "B6")] { assert_eq!(named(what).as_deref(), Some(cell), "{what}"); }
    }
    #[test]
    fn words_that_only_look_like_a_cell_name_none() {
        for what in ["cell", "empty cell below March", "", "F5 key", "press F5 key", "B2B report", "Q4 results", "H1 heading", "A1:B5", "range A1:B5", "A1 to B5", "cells A1 B5", "A5:9", "A5-A9", "cell below A4", "cell below cell A4",
            "the cell right of B4", "next to A5", "chart at D5", "fill handle of cell A5", "Name Box A5", "Save", "mp3 file", "März 2026"] { assert_eq!(named(what), None, "{what}"); }
    }
    #[test]
    fn what_stands_in_a_cell_may_look_like_an_address() {
        assert!(fits("Q4", "B1", "Q4 results") && fits("A5", "A5", "") && fits("A5", "$A$5", "x"));
        assert!(!fits("A5", "A4", "March") && !fits("A5", "A4", "A50"));
    }
}
