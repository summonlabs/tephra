//! A click lands on the middle of what it is for. A model reads a place from a picture and is often a few pixels too high: on 2027-01-01 it
//! clicked 12 above a link "Download" and 23 above the button "Send", again and again, while Windows knew where both are. So the thing a
//! click names is looked for close to its point, and the click goes there. Nothing is moved on a guess: if two fit equally, the model is asked.

/// Something in a window. `usable` is what can be clicked; the rest only tells what stands in a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing { pub name: String, pub kind: String, pub at: [i32; 4], pub usable: bool, pub off: bool }
impl Thing {
    pub fn middle(&self) -> (i32, i32) { ((self.at[0] + self.at[2]) / 2, (self.at[1] + self.at[3]) / 2) }
    fn has(&self, (x, y): (i32, i32)) -> bool { x >= self.at[0] && x < self.at[2] && y >= self.at[1] && y < self.at[3] }
    fn holds(&self, o: &Thing) -> bool { self.at != o.at && self.at[0] <= o.at[0] && self.at[1] <= o.at[1] && self.at[2] >= o.at[2] && self.at[3] >= o.at[3] }
    /// How far a point is from its edge, to the side and up or down.
    fn off_by(&self, (x, y): (i32, i32)) -> (i32, i32) { ((self.at[0] - x).max(x - self.at[2] + 1).max(0), (self.at[1] - y).max(y - self.at[3] + 1).max(0)) }
}
#[derive(Debug, PartialEq)]
pub enum Aim { /** As the model said. */ Stay, /** On this thing. */ To(usize), /** One of these, and nothing tells which. */ Which(Vec<usize>) }

/// Words that only say what kind of thing it is or how it looks.
const KIND: &[&str] = &["the", "a", "an", "of", "to", "in", "on", "for", "and", "this", "that", "button", "field", "box", "link", "icon", "tab", "menu", "item", "option", "entry", "list", "dropdown", "checkbox", "text", "control", "click", "press", "again", "here", "orange", "blue", "red", "green", "white", "black", "gray", "grey", "desktop", "taskbar", "app", "window", "windows", "running", "pinned"];
/// What comes after these only says where the thing is.
const BESIDE: &[&str] = &["next", "above", "below", "beside", "near", "under", "underneath", "left", "right", "behind", "between", "before", "after", "over", "outside"];
const WITHIN: &[&str] = &["for", "in", "of", "on", "at", "from", "to", "with", "inside", "within"];
fn words(s: &str) -> Vec<String> { s.to_lowercase().replace(['\u{2019}', '\''], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect() }
/// A button of the taskbar without what Windows adds: "Claude - 1 running window pinned".
pub fn on_bar(name: &str) -> String { let n = name.strip_suffix(" pinned").unwrap_or(name); match n.rfind(" - ") { Some(at) if n.contains("running window") => n[..at].into(), _ => n.into() } }
pub fn telling(s: &str) -> Vec<String> { words(s).into_iter().filter(|w| !KIND.contains(&w.as_str())).collect() }
fn same(a: &str, b: &str) -> bool { a == b || a.len() > 3 && b.len() > 3 && (a.starts_with(b) || b.starts_with(a)) }

/// What the click is for, and the words that tell where that is.
fn split(what: &str) -> (Vec<String>, Vec<String>) {
    let all = words(what);
    let bare = |l: &[String]| l.iter().filter(|w| !KIND.contains(&w.as_str())).cloned().collect::<Vec<_>>();
    // "Left arrow" is a name, "left of the arrow" is a place.
    let beside = (1..all.len()).find(|n| BESIDE.contains(&all[*n].as_str()) && (!["left", "right", "next", "before", "after"].contains(&all[*n].as_str()) || all.get(n + 1).is_some_and(|w| ["of", "to", "the"].contains(&w.as_str()))));
    // "Download link, Daily Installs": what comes after the comma is the row.
    let comma = what.find([',', ';', '(']).map(|n| words(&what[..n]).len());
    let within = (1..beside.unwrap_or(all.len())).find(|n| (comma == Some(*n) || WITHIN.contains(&all[*n].as_str())) && !bare(&all[..*n]).is_empty());
    match (within, beside) {
        (Some(n), _) => (bare(&all[..n]), bare(&all[n..])),
        (None, Some(n)) => (bare(&all[..n]), if ["under", "below", "underneath"].contains(&all[n].as_str()) { bare(&all[n + 1..]) } else { vec![] }),
        _ => (bare(&all), vec![]),
    }
}
/// How well a name fits: how many words of it were said if all of them were, or if all that was said stands in it.
fn fit(head: &[String], name: &str) -> usize {
    let own = telling(name);
    if own.is_empty() || head.is_empty() { return 0; }
    let hit = own.iter().filter(|w| head.iter().any(|h| same(h, w))).count();
    if hit == own.len() { return hit * 10 + 5; }
    if head.iter().all(|h| own.iter().any(|w| same(h, w))) || hit * 2 > own.len() { hit * 10 } else { 0 }
}

/// Whether nothing has to be looked for: the words name nothing, or what is at the point, by its kind and name, is just what they name. `there`
/// is as ask::at tells it. Looking for all that is around takes seconds in a large window, and most clicks are right.
pub fn sure(what: &str, there: Option<&str>) -> bool {
    let (head, tail) = split(what);
    if head.is_empty() { return !words(what).iter().skip(1).any(|w| BESIDE.contains(&w.as_str()) || w == "beneath"); }
    let Some((kind, rest)) = there.and_then(|t| t.split_once('"')) else { return false };
    let name = telling(rest.split('"').next().unwrap_or_default());
    // With words for a row, the same link of another row may be at the point.
    tail.is_empty() && ["button", "link", "menu item", "tab item", "check box", "radio button", "combo box", "split button", "edit"].contains(&kind.trim().to_lowercase().as_str())
        && !name.is_empty() && name.iter().all(|w| head.iter().any(|h| same(h, w))) && head.iter().all(|h| name.iter().any(|w| same(h, w)))
}
/// A part of a thing that has no name of its own, such as the small arrow behind an item that opens its menu.
const PART: &[&str] = &["arrow", "chevron", "submenu", "edge", "border", "corner", "handle", "line", "triangle", "caret"];
/// Where to click on a thing: on what shows its name inside it, as a wide cell holds its link at the left. In something wide without that, the place
/// to the side stays as the model said, and only the height is put right.
pub fn spot(all: &[Thing], n: usize, at: (i32, i32)) -> (i32, i32) {
    let (t, name) = (&all[n], telling(&all[n].name));
    let size = |t: &Thing| (t.at[2] - t.at[0]) as i64 * (t.at[3] - t.at[1]) as i64;
    if let Some(o) = all.iter().filter(|o| t.holds(o) && telling(&o.name) == name).min_by_key(|o| size(o)) { return o.middle(); }
    let (w, h, m) = (t.at[2] - t.at[0], t.at[3] - t.at[1], t.middle());
    if w > h * 4 { (at.0.clamp(t.at[0] + h / 2, t.at[2] - h / 2), m.1) } else { m }
}
/// The only thing around that fits, if at the point is something else that can be clicked. "Pie chart button" was clicked on "Column".
pub fn elsewhere(what: &str, all: &[Thing], at: (i32, i32)) -> Option<(usize, usize)> {
    let head = split(what).0;
    let hit = (0..all.len()).filter(|n| all[*n].usable && all[*n].has(at)).min_by_key(|n| { let t = &all[*n]; (t.at[2] - t.at[0]) as i64 * (t.at[3] - t.at[1]) as i64 })?;
    if telling(&all[hit].name).is_empty() || fit(&head, &all[hit].name) > 0 || telling(&all[hit].name).iter().any(|w| head.iter().any(|h| same(h, w))) { return None; }
    match aim(what, all, at, (i32::MAX / 2, i32::MAX / 2)) { Aim::To(n) if fit(&head, &all[n].name) >= 15 => Some((hit, n)), _ => None }
}
/// Where a click goes that is for `what`. `reach` is how far the thing may be from the point, to the side and up or down.
pub fn aim(what: &str, all: &[Thing], at: (i32, i32), reach: (i32, i32)) -> Aim {
    let (head, tail) = split(what);
    if head.is_empty() { return beside(what, all, at, reach).map_or(Aim::Stay, |n| inside(&all[n], n, at)); }
    // Beside the item is then just where it was meant to go.
    let part = head.last().is_some_and(|w| PART.contains(&w.as_str())) && !all.iter().any(|t| t.usable && fit(&head, &t.name) > 0 && telling(&t.name).contains(head.last().unwrap()));
    let reach = if part { (0, reach.1) } else { reach };
    let close: Vec<usize> = (0..all.len()).filter(|n| { let t = &all[*n]; let (x, y) = t.off_by(at); t.usable && !t.off && x <= reach.0 && y <= reach.1 }).collect();
    let rated: Vec<(usize, usize)> = close.iter().map(|n| (*n, fit(&head, &all[*n].name))).filter(|r| r.1 > 0).collect();
    let most = rated.iter().map(|r| r.1).max().unwrap_or(0);
    if most == 0 { return beside(what, all, at, reach).map_or(Aim::Stay, |n| inside(&all[n], n, at)); }
    let mut best: Vec<usize> = rated.iter().filter(|r| r.1 == most).map(|r| r.0).collect();
    // A cell or a group that only holds the thing repeats its name.
    let outer: Vec<usize> = best.iter().copied().filter(|n| best.iter().any(|m| m != n && all[*n].holds(&all[*m]))).collect();
    best.retain(|n| !outer.contains(n));
    if best.len() > 1 && !tail.is_empty() {
        // Ten rows with the same link: the one is meant whose row says so.
        // And of ten columns the one whose head says so.
        let row = |n: usize| {
            let (t, mid) = (&all[n], all[n].middle().1);
            tail.iter().filter(|w| all.iter().any(|o| (o.at[1] <= mid && o.at[3] > mid && o.at[3] - o.at[1] <= (t.at[3] - t.at[1]) * 4 || o.at[3] <= t.at[1] && o.at[0] < t.at[2] && o.at[2] > t.at[0] && o.kind.to_lowercase().contains("header")) && words(&o.name).iter().any(|v| v == *w || v.len() > 3 && same(v, w)))).count()
        };
        let most = best.iter().map(|n| row(*n)).max().unwrap_or(0);
        best.retain(|n| row(*n) == most);
    }
    if best.len() > 1 { if let Some(n) = best.iter().find(|n| all[**n].has(at)) { return inside(&all[*n], *n, at); } }
    let far = |n: usize| { let (x, y) = all[n].off_by(at); x.max(y) };
    best.sort_by_key(|n| far(*n));
    match best.as_slice() {
        [] => Aim::Stay,
        [one] => inside(&all[*one], *one, at),
        [one, two, ..] => {
            if far(*one) * 2 + 6 < far(*two) { return Aim::To(*one); }
            // The cell that was hit holds just one of them.
            let cell = all.iter().filter(|c| c.has(at) && best.iter().filter(|n| c.holds(&all[**n])).count() == 1).min_by_key(|c| (c.at[2] - c.at[0]) as i64 * (c.at[3] - c.at[1]) as i64);
            if let Some(n) = cell.and_then(|c| best.iter().find(|n| c.holds(&all[**n]))) { return Aim::To(*n); }
            Aim::Which(best.into_iter().take(4).collect())
        }
    }
}
/// A point well inside stays, as a place in a long field or a row may be meant. One at the very edge goes to the middle.
fn inside(t: &Thing, n: usize, at: (i32, i32)) -> Aim {
    let (w, h) = (t.at[2] - t.at[0], t.at[3] - t.at[1]);
    let well = |p: i32, a: i32, b: i32, size: i32| p - a >= size / 5 && b - p > size / 5;
    if t.has(at) && (well(at.1, t.at[1], t.at[3], h) && (w > h * 4 || well(at.0, t.at[0], t.at[2], w))) { Aim::Stay } else { Aim::To(n) }
}

/// Where something lies that is told by its neighbour: "the field below Email", "the icon left of Send". The neighbour has the name, so it is found
/// surely, and what is meant is the next thing from it in that direction.
fn beside(what: &str, all: &[Thing], at: (i32, i32), reach: (i32, i32)) -> Option<usize> {
    let said = words(what);
    let (from, way) = said.iter().enumerate().skip(1).find_map(|(n, w)| Some((n, match w.as_str() {
        "below" | "under" | "underneath" | "beneath" => (0, 1), "above" | "over" => (0, -1),
        "left" if said.get(n + 1).is_some_and(|w| w == "of") => (-1, 0), "right" if said.get(n + 1).is_some_and(|w| w == "of") => (1, 0),
        "after" | "behind" => (1, 0), "before" => (-1, 0), "beside" => (2, 0), "next" if said.get(n + 1).is_some_and(|w| w == "to") => (2, 0), _ => return None })))?;
    // "The empty space above Save" is no thing.
    if said[..from].iter().any(|w| ["empty", "space", "area", "blank", "background", "nothing"].contains(&w.as_str())) { return None; }
    let name: Vec<String> = said[from + 1..].iter().filter(|w| !KIND.contains(&w.as_str())).cloned().collect();
    let best = (0..all.len()).map(|n| (fit(&name, &all[n].name), n)).filter(|r| r.0 > 0).max_by_key(|(f, n)| (*f, std::cmp::Reverse((all[*n].at[2] - all[*n].at[0]) as i64 * (all[*n].at[3] - all[*n].at[1]) as i64)))?;
    // Two neighbours of that name tell nothing.
    if all.iter().enumerate().any(|(n, t)| n != best.1 && fit(&name, &t.name) == best.0 && !t.holds(&all[best.1]) && !all[best.1].holds(t) && t.at != all[best.1].at) { return None; }
    let a = all[best.1].at;
    let along = |t: &Thing| if way.1 == 0 { t.at[1] < a[3] && t.at[3] > a[1] } else { t.at[0] < a[2] && t.at[2] > a[0] };
    let far = |t: &Thing| match way { (0, 1) => t.at[1] - a[3], (0, _) => a[1] - t.at[3], (1, _) => t.at[0] - a[2], (-1, _) => a[0] - t.at[2], _ => (t.at[0] - a[2]).max(a[0] - t.at[2]) };
    // A field is meant, or something that is pressed.
    let wants = |t: &Thing| { let kind = t.kind.to_lowercase(); let field = ["edit", "combo box", "spinner"].contains(&kind.as_str()); let said = |l: &[&str]| said[..from].iter().any(|w| l.contains(&w.as_str())); if said(&["field", "box", "input", "textbox"]) { field } else if said(&["button", "icon", "link"]) { !field } else { true } };
    let n = (0..all.len()).filter(|n| { let t = &all[*n]; *n != best.1 && t.usable && !t.off && along(t) && far(t) >= -4 && wants(t) && !t.holds(&all[best.1]) }).min_by_key(|n| far(&all[*n]))?;
    let (x, y) = all[n].off_by(at);
    (x <= reach.0 && y <= reach.1).then_some(n)
}
/// The name of a window that a click is said to be for, such as "Tephra" in "Tephra window below Claude".
pub fn window_of(what: &str) -> Option<String> {
    let all: Vec<&str> = what.split_whitespace().collect();
    let at = all.iter().position(|w| w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()) == "window")?;
    let name: Vec<&str> = all[..at].iter().copied().filter(|w| !KIND.contains(&w.to_lowercase().as_str())).collect();
    (!name.is_empty() && name.len() <= 4).then(|| name.join(" "))
}
/// A name of a program without the words that only say that it is one: "Claude Desktop", "the Spotify app".
pub fn bare_name(words: &str) -> Option<String> {
    let all: Vec<&str> = words.split_whitespace().collect();
    let rest: Vec<&str> = all.iter().copied().filter(|w| !["the", "desktop", "app", "application", "program", "window", "client", "browser", "tab"].contains(&w.to_lowercase().as_str())).collect();
    (!rest.is_empty() && rest.len() < all.len()).then(|| rest.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(name: &str, kind: &str, at: [i32; 4]) -> Thing { Thing { name: name.into(), kind: kind.into(), at, usable: ["link", "button", "edit", "tab item", "item"].contains(&kind), off: false } }
    /// The page of 2027-01-01, 19:19: rows of reports, each with the same link. Measured from the picture of that moment.
    fn reports() -> Vec<Thing> {
        let mut all = vec![];
        for (n, name) in ["Daily Acquisitions", "Daily Installs", "Daily Acquisitions", "Daily Installs"].iter().enumerate() {
            let y = 534 + n as i32 * 31;
            all.push(t(name, "text", [244, y + 7, 312, y + 23]));
            all.push(t("Download", "item", [610, y, 750, y + 31]));
            all.push(t("Download", "link", [618, y + 8, 670, y + 23]));
            all.push(t(["2027-01-01", "2027-01-01", "2026-12-31", "2026-12-31"][n], "text", [900, y + 7, 990, y + 23]));
        }
        all
    }
    #[test]
    fn the_misses_of_the_first_of_january_hit() {
        let all = reports();
        for x in [632, 645, 647] { assert_eq!(aim("Download for Daily Installs, January 1", &all, (x, 568), (60, 45)), Aim::To(6), "{x}"); }
        let claude = [t("Session", "group", [782, 140, 1604, 670]), t("Prompt", "edit", [1000, 565, 1505, 612]), t("Press and hold to record", "button", [1461, 618, 1478, 636]), t("Send", "button", [1484, 618, 1501, 636])];
        for what in ["Send button in Claude Desktop", "orange up arrow send button", "Send"] { assert_eq!(aim(what, &claude, (1493, 604), (45, 45)), Aim::To(3), "{what}"); }
        assert_eq!(aim("prompt box", &claude, (1278, 605), (45, 45)), Aim::To(1));
        let bar = [t("Visual Studio Code pinned", "button", [967, 872, 989, 898]), t("Tephra - 1 running window pinned", "button", [990, 872, 1012, 898]), t("Claude - 1 running window pinned", "button", [1058, 872, 1080, 898]), t("OpenCode - 1 running window pinned", "button", [1104, 872, 1126, 898])].map(|b| Thing { name: on_bar(&b.name), ..b });
        assert_eq!(aim("Claude Desktop orange starburst taskbar icon", &bar, (1115, 883), (9999, 60)), Aim::To(2));
    }
    #[test]
    fn a_neighbour_in_the_wrong_row_is_corrected() {
        // Right on a link, but on the one of the row above.
        assert_eq!(aim("Download for Daily Installs", &reports(), (640, 549), (60, 45)), Aim::To(6));
        assert_eq!(aim("Download for Daily Acquisitions", &reports(), (640, 549), (60, 45)), Aim::Stay);
    }
    #[test]
    fn two_that_fit_equally_are_asked_about() {
        let all = [t("Download", "link", [618, 540, 670, 556]), t("Download", "link", [618, 572, 670, 588])];
        assert_eq!(aim("Download", &all, (640, 563), (60, 45)), Aim::Which(vec![0, 1]));
        assert_eq!(aim("Download", &all, (640, 569), (60, 45)), Aim::To(1));
    }
    #[test]
    fn what_is_beside_something_is_not_that_thing() {
        let all = [t("Send", "button", [1484, 618, 1501, 636]), t("Left arrow", "button", [100, 100, 120, 120])];
        for what in ["message field next to Send", "empty space above the Send button", "the area below Send", "attachment icon left of Send"] { assert_eq!(aim(what, &all, (1470, 600), (60, 45)), Aim::Stay, "{what}"); }
        assert_eq!(aim("left arrow", &all, (110, 126), (45, 45)), Aim::To(1));
    }
    #[test]
    fn a_good_point_stays_and_nothing_far_is_taken() {
        let all = [t("Save", "button", [100, 100, 160, 124]), t("Search or enter address", "edit", [300, 20, 1100, 48]), t("Close", "button", [500, 500, 520, 520])];
        assert_eq!(aim("Save button", &all, (128, 111), (45, 45)), Aim::Stay);
        assert_eq!(aim("Save button", &all, (128, 101), (45, 45)), Aim::To(0));
        assert_eq!(aim("address field", &all, (1050, 33), (45, 45)), Aim::Stay);
        assert_eq!(aim("Close", &all, (300, 300), (45, 45)), Aim::Stay);
        assert_eq!(aim("blue bird picture", &all, (128, 130), (45, 45)), Aim::Stay);
        assert_eq!(aim("", &all, (128, 130), (45, 45)), Aim::Stay);
    }
    /// The same page as Firefox really tells it: the link is a group that can be pressed, and the cell around it has its name as well.
    #[test]
    fn a_wide_cell_gives_way_to_the_link_in_it() {
        let mut all = vec![];
        for (n, name) in ["Daily Acquisitions", "Daily Installs", "Daily Acquisitions"].iter().enumerate() {
            let y = 535 + n as i32 * 31;
            all.push(t(&format!("{name} {name} (Apps and games) Download TitleId 2027-01-01"), "item", [209, y, 1565, y + 31]));
            all.push(t(name, "item", [209, y, 330, y + 31]));
            all.push(t("Download", "item", [616, y, 746, y + 31]));
            all.push(Thing { usable: true, ..t("Download", "group", [619, y + 7, 669, y + 23]) });
        }
        for (x, y, what) in [(640, 565, "Download for Daily Installs, 2027-01-01"), (650, 570, "Download link for Daily Installs, 2027-01-01"), (681, 581, "Download link, Daily Installs 2027-01-01"), (681, 581, "Download under Status/Actions for Daily Installs 2027-01-01")] {
            let Aim::To(n) = aim(what, &all, (x, y), (45, 45)) else { panic!("{what}") };
            assert_eq!(spot(&all, n, (x, y)), (644, 581), "{what}");
        }
        // If the link did not tell that it can be pressed, the cell is taken, and still its text is clicked.
        for a in &mut all { if a.kind == "group" { a.usable = false; } }
        let Aim::To(n) = aim("Download for Daily Installs", &all, (640, 563), (45, 45)) else { panic!() };
        assert_eq!(spot(&all, n, (640, 563)), (644, 581));
        // And without any of that, only the height changes.
        all.retain(|a| a.kind != "group");
        let Aim::To(n) = aim("Download for Daily Installs", &all, (640, 563), (45, 45)) else { panic!() };
        assert_eq!(spot(&all, n, (640, 563)), (640, 581));
    }
    #[test]
    fn a_thing_is_found_from_its_neighbour() {
        let all = [t("Email", "text", [100, 100, 150, 120]), t("", "edit", [100, 126, 400, 150]), t("Phone", "text", [100, 170, 150, 190]), t("", "edit", [100, 196, 400, 220]), t("Attach a file", "button", [1440, 618, 1460, 636]), t("Send", "button", [1484, 618, 1501, 636]), t("", "button", [1464, 618, 1480, 636])];
        for (what, at, is) in [("the field below Email", (200, 118), 1), ("input under Phone", (200, 236), 3), ("icon left of Send", (1472, 600), 6), ("small button next to Send", (1470, 645), 6)] { assert_eq!(aim(what, &all, at, (45, 45)), Aim::To(is), "{what}"); }
        // Too far from where the model saw it, or nothing of that kind there: as the model said.
        for (what, at) in [("the field below Email", (900, 500)), ("the field left of Send", (1472, 600)), ("the empty space above Send", (1490, 600)), ("field below Address", (200, 118))] { assert_eq!(aim(what, &all, at, (45, 45)), Aim::Stay, "{what}"); }
    }
    #[test]
    fn of_two_columns_the_head_tells_which() {
        let all = [t("Columns included", "column header", [760, 510, 1100, 532]), t("Filters applied", "column header", [1101, 510, 1230, 532]), t("Copy", "button", [1040, 540, 1064, 560]), t("Copy", "button", [1066, 540, 1090, 560]), t("Copy", "button", [1180, 540, 1204, 560])];
        assert_eq!(aim("Copy under Filters applied", &all, (1165, 535), (80, 45)), Aim::To(4));
        assert_eq!(aim("Copy for Filters applied", &all, (1110, 530), (80, 45)), Aim::To(4));
    }
    #[test]
    fn a_part_beside_a_thing_is_left_alone() {
        let all = [t("Data Labels", "item", [878, 431, 937, 451]), t("Send", "button", [1484, 618, 1501, 636])];
        for what in ["Data Labels submenu arrow", "Data Labels submenu"] { assert_eq!(aim(what, &all, (955, 439), (45, 45)), Aim::Stay, "{what}"); }
        assert_eq!(aim("Send arrow", &all, (1493, 604), (45, 45)), Aim::To(1));
    }
    #[test]
    fn another_button_far_from_the_one_that_is_meant_is_told() {
        let all = [t("Insert Pie or Doughnut Chart", "button", [430, 83, 454, 99]), t("Recommended Charts", "button", [375, 50, 428, 95]), t("Column", "button", [610, 50, 636, 85]), t("Insert Column or Bar Chart", "button", [430, 50, 454, 66])];
        assert_eq!(elsewhere("Pie chart button", &all, (622, 72)), Some((2, 0)));
        assert_eq!((elsewhere("Column", &all, (622, 72)), elsewhere("red thing", &all, (622, 72)), elsewhere("Pie chart button", &all, (900, 300))), (None, None, None));
    }
    #[test]
    fn a_click_that_is_right_needs_no_search() {
        for (what, there) in [("Send button", "button \"Send\""), ("here", "pane \"\""), ("Bold", "Button \"Bold\", switched off"), ("the Save link", "link \"Save\"")] { assert!(sure(what, Some(there)), "{what}"); }
        for (what, there) in [("Download for Daily Installs", "link \"Download\""), ("Save as", "button \"Save\""), ("Download", "item \"Download\""), ("Send", "group \"Session\"")] { assert!(!sure(what, Some(there)), "{what}"); }
        assert!(!sure("Send", None) && sure("", None));
    }
    #[test]
    fn a_longer_name_beats_its_neighbour() {
        let all = [t("Save", "button", [100, 100, 160, 124]), t("Save As", "button", [100, 126, 160, 150]), Thing { off: true, ..t("Undo", "button", [200, 100, 230, 124]) }];
        assert_eq!(aim("Save as", &all, (128, 118), (45, 45)), Aim::To(1));
        assert_eq!(aim("Save", &all, (128, 130), (45, 45)), Aim::To(0));
        assert_eq!(aim("Undo", &all, (210, 130), (45, 45)), Aim::Stay);
    }
    #[test]
    fn names_of_windows_and_programs() {
        assert_eq!(window_of("Tephra window below Claude to bring it to front").as_deref(), Some("Tephra"));
        assert_eq!((window_of("Send button"), window_of("the window")), (None, None));
        assert_eq!((bare_name("claude desktop").as_deref(), bare_name("the spotify app").as_deref(), bare_name("excel"), bare_name("desktop")), (Some("claude"), Some("spotify"), None, None));
    }
}
