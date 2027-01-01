//! Tasks the user has shown once. Each is a text file in plain words that the user can read and change: which program, which button by
//! its name, what went into which field. The model reads it as a guide and looks at every step for itself; nothing plays it back.
//! What is written down comes from `recorder.rs`. Here is what it is called, what is left out, and how it is kept.
use crate::{draw, patch::Patch};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::{fs, time::{Duration, SystemTime, UNIX_EPOCH}};
use tauri::{AppHandle, Manager};

/// Stands before the number of a picture, in a step and as the name for use_control.
pub const PICTURE: &str = "learned ";
/// The most of a text that is written down.
const TEXT: usize = 2000;
/// The longest a guide may be, in characters.
const LONGEST: usize = 40_000;
/// How long a deleted one can still be brought back.
const GONE: Duration = Duration::from_secs(60);

/// Something in a window, by what Windows calls it. `within` is the row, group or menu it is in, if that has a name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thing { pub kind: String, pub name: String, pub within: String }
/// The window something was done in. Only its name and its program are written down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window { pub id: usize, pub program: String, pub title: String }
/// One thing the user did.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Use { what: Thing, count: u32, right: bool },
    /// A box that was ticked or not.
    Turn { what: Thing, on: bool },
    /// Something without a name: its picture, if it can be recognised by one, and about where it was.
    Look { picture: Option<String>, kind: String, place: String, count: u32, right: bool },
    /// What a field holds now, or with `add` what was written into a document.
    Put { what: Thing, value: String, copied: bool, add: bool },
    Drag { from: Option<Thing>, to: Option<Thing> },
    Press(String),
    /// A field for a password or the like. What was typed is not known here.
    Secret(Thing),
    /// A field that does not say what it is.
    Unkept(Thing),
    /// Something in a program that is never looked into.
    Gap,
}
/// What something without a name looks like, and in how large a window.
pub struct Shot { pub id: String, pub program: String, pub size: [i32; 2], pub wide: i32, pub high: i32, pub pixels: Vec<u8> }
/// What has been written down so far. It is only in memory until it is kept.
#[derive(Default)]
pub struct Notes { pub deeds: Vec<(Window, Deed)>, pub shots: Vec<Shot> }

/// In one line and without the marks that names stand in.
fn clean(s: &str, most: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
    if s.chars().count() > most { s.chars().take(most).chain("...".chars()).collect() } else { s }
}
impl Thing {
    fn words(&self) -> String {
        let kind = if self.kind.trim().is_empty() { "thing".into() } else { clean(&self.kind, 40) };
        let name = if self.name.trim().is_empty() { " without a name".into() } else { format!(" \"{}\"", clean(&self.name, 80)) };
        let within = if self.within.trim().is_empty() { String::new() } else { format!(" in \"{}\"", clean(&self.within, 80)) };
        format!("the {kind}{name}{within}")
    }
}
impl Deed {
    /// In words that both the user and the model read.
    pub fn words(&self) -> String {
        let press = |count: u32, right: bool| match (count, right) { (_, true) => "Right-click", (2.., _) => "Double-click", _ => "Use" };
        match self {
            Deed::Use { what, count, right } => format!("{} {}.", press(*count, *right), what.words()),
            Deed::Turn { what, on } => format!("Turn {} {}.", if *on { "on" } else { "off" }, what.words()),
            Deed::Look { picture, kind, place, count, right } => {
                let (how, kind) = (match press(*count, *right) { "Use" => "Click", other => other }, if kind.trim().is_empty() { "something".into() } else { format!("a {}", clean(kind, 40)) });
                match picture {
                    Some(id) => format!("{how} what the picture \"{PICTURE}{id}\" shows, {kind} without a name in the {place} of the window."),
                    None => format!("{how} {kind} without a name in the {place} of the window. It could not be described, so look what belongs here, or ask."),
                }
            }
            Deed::Put { what, value, copied, add } => {
                let from = if *copied { ", which was copied before" } else { "" };
                if *add && value.contains(['\n', '\r']) {
                    let lines: Vec<String> = value.chars().take(TEXT).collect::<String>().replace("\r\n", "\n").replace('\r', "\n").trim_matches('\n').lines().map(|l| format!("   > {l}")).collect();
                    return format!("Write this into {}{from}:\n{}", what.words(), lines.join("\n"));
                }
                if value.trim().is_empty() { return format!("Empty {}.", what.words()); }
                format!("{} \"{}\" into {}{from}.", if *add { "Write" } else { "Put" }, clean(value, TEXT), what.words())
            }
            Deed::Drag { from: Some(from), to: Some(to) } => format!("Drag {} to {}.", from.words(), to.words()),
            Deed::Drag { .. } => "Something was dragged here that has no name. Look what belongs here, or ask.".into(),
            Deed::Press(keys) => format!("Press {keys}."),
            Deed::Secret(what) => format!("The user fills in {} themself. Ask them to, and wait until they are done.", what.words()),
            Deed::Unkept(what) => format!("What was typed into {} was not written down. If it is needed, ask the user.", what.words()),
            Deed::Gap => "The user did something in a program or window that Tephra never looks into, such as one for passwords or a private window of a browser. Ask them to do it.".into(),
        }
    }
    /// The field it is about, if it says what went into one.
    fn field(&self) -> Option<&Thing> { match self { Deed::Put { what, .. } | Deed::Secret(what) | Deed::Unkept(what) => Some(what), _ => None } }
}

impl Notes {
    /// Writes one down. What it makes needless goes: the click into a field that was filled, or its earlier value.
    pub fn add(&mut self, window: &Window, mut deed: Deed) {
        if let Deed::Put { what, value, .. } = &deed { if private_value(value) { deed = Deed::Secret(what.clone()); } }
        let field = deed.field().cloned();
        while let Some((_, last)) = self.deeds.last().filter(|(w, _)| w.id == window.id) {
            match (&mut deed, last) {
                (Deed::Gap, Deed::Gap) => return,
                (Deed::Use { what, count, right: false }, Deed::Use { what: before, count: 1, right: false }) if *count > 1 && what == before => {}
                (Deed::Look { count, right: false, .. }, Deed::Look { count: 1, right: false, .. }) if *count > 1 => {}
                (Deed::Put { copied, .. }, Deed::Press(keys)) if keys == "ctrl+v" => *copied = true,
                (Deed::Put { what, value, copied, add }, Deed::Put { what: before, value: old, copied: had, .. }) if what == before => {
                    if *add { *value = format!("{old}{value}"); }
                    *copied |= *had;
                }
                (_, Deed::Use { what, right: false, .. }) if Some(what) == field.as_ref() => {}
                (Deed::Secret(_) | Deed::Unkept(_), before) if before.field().is_some() && before.field() == field.as_ref() => {}
                _ => break,
            }
            self.deeds.pop();
        }
        self.deeds.push((window.clone(), deed));
    }
    /// The whole guide.
    pub fn text(&self, name: &str, day: &str) -> String {
        let mut out = format!("# {}\n\nShown on {}. Change, add or take out lines as you like. Texts in quotes are from that day.\n", clean(name, 80), clean(day, 40));
        let mut at: Option<usize> = None;
        for (n, (w, deed)) in self.deeds.iter().enumerate() {
            if at != Some(w.id) && *deed != Deed::Gap {
                let title = if w.title.trim().is_empty() { String::new() } else { format!(", window \"{}\"", clean(&w.title, 120)) };
                out += &format!("\n## In {}{title}\n\n", clean(w.program.trim_end_matches(".exe"), 60));
                at = Some(w.id);
            }
            out += &format!("{}. {}\n", n + 1, deed.words());
        }
        out
    }
}

/// Whether a field is for something that nobody else should know, by its name. A page that shows a password on request no longer calls
/// the field one, so its name counts as well.
pub fn private_name(name: &str) -> bool {
    const PARTS: [&str; 26] = ["password", "passwort", "kennwort", "passwd", "passcode", "passphrase", "contraseña", "mot de passe", "wachtwoord", "hasło", "парол", "密码", "パスワード", "비밀번호",
        "security code", "verification code", "one-time", "card number", "kartennummer", "social security", "api key", "private key", "recovery key", "recovery code", "secret key", "client secret"];
    const WORDS: [&str; 11] = ["pin", "senha", "tan", "otp", "cvv", "cvc", "cvv2", "ssn", "2fa", "secret", "token"];
    let name = name.to_lowercase();
    PARTS.iter().any(|p| name.contains(p)) || name.split(|c: char| !c.is_alphanumeric()).any(|w| WORDS.contains(&w))
}
/// Whether a text is the number of a payment card: 13 to 19 digits whose last one fits the others.
pub fn private_value(value: &str) -> bool {
    let value = value.trim();
    if value.chars().any(|c| !c.is_ascii_digit() && c != ' ' && c != '-') { return false; }
    let digits: Vec<u32> = value.chars().filter_map(|c| c.to_digit(10)).collect();
    (13..=19).contains(&digits.len()) && digits.iter().rev().enumerate().map(|(n, d)| if n % 2 == 1 { if d * 2 > 9 { d * 2 - 9 } else { d * 2 } } else { *d }).sum::<u32>() % 10 == 0
}
/// Browsers of which nothing tells for sure, in a source that can be read, whether a window is a private one. Nothing in them is written down.
const UNTOLD: [&str; 17] = ["opera.exe", "vivaldi.exe", "arc.exe", "librewolf.exe", "waterfox.exe", "zen.exe", "floorp.exe", "thorium.exe", "whale.exe", "browser.exe", "maxthon.exe", "palemoon.exe", "duckduckgo.exe", "iexplore.exe", "comet.exe", "dia.exe", "seamonkey.exe"];
/// Browsers built on Chromium that can be told by the name they give to screen readers.
const TOLD: [&str; 4] = ["chrome.exe", "chromium.exe", "brave.exe", "msedge.exe"];
/// Whether a window is one of a browser, whose private windows are left out.
pub fn browser(program: &str) -> bool { let p = program.to_lowercase(); p == "firefox.exe" || TOLD.contains(&p.as_str()) || UNTOLD.contains(&p.as_str()) }
/// What stands after the name of a browser at the end of a title, without the word for a test version. None if no such name is in it.
fn after_browser(title: &str) -> Option<&str> {
    // A Korean Chrome is only called Chrome in its titles.
    let end = ["google chrome", "chromium", "brave", "microsoft edge", "chrome"].iter().filter_map(|b| title.rfind(b).map(|at| at + b.len())).max()?;
    let mut rest = title[end..].trim();
    while let Some(r) = ["for testing", "beta", "dev", "canary", "nightly"].iter().find_map(|w| rest.strip_prefix(w)) { rest = r.trim(); }
    Some(rest)
}
/// Programs that keep passwords, and windows of a browser that are meant to leave no trace. Nothing in them is written down. `spoken` is the
/// name that the browser itself gives to screen readers: Chrome and Brave say only there that a window is a private one ("New Tab - Google
/// Chrome (Incognito)", in `BrowserView::GetAccessibleWindowTitle` of Chromium), Firefox says it in the title. The words for it differ in every language, so what
/// counts is that the end of the name is the one of an ordinary window. One that cannot be told for sure is taken for private.
pub fn private_window(program: &str, title: &str, spoken: Option<&str>) -> bool {
    const PROGRAMS: [&str; 13] = ["keepass", "1password", "bitwarden", "dashlane", "lastpass", "nordpass", "protonpass", "proton pass", "enpass", "roboform", "credentialui", "consent.exe", "logonui"];
    const MARKS: [&str; 6] = ["inprivate", "incognito", "inkognito", "private browsing", "privater modus", "navigation privée"];
    const DASHES: [char; 3] = ['-', '\u{2013}', '\u{2014}'];
    // Edge has a sign without width in its own name, and some languages have signs for the direction.
    let plain = |s: &str| s.to_lowercase().chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')).collect::<String>().trim().to_string();
    let (program, title, spoken) = (program.to_lowercase(), plain(title), spoken.map(plain).filter(|s| !s.is_empty()));
    if program.is_empty() || PROGRAMS.iter().any(|p| program.contains(p)) || MARKS.iter().any(|m| title.contains(m) || spoken.as_ref().is_some_and(|s| s.contains(m))) { return true; }
    if UNTOLD.contains(&program.as_str()) { return true; }
    if program == "firefox.exe" {
        // "A page — Mozilla Firefox". A private one has more words after that name, or in French, Russian and Hebrew before it.
        return !["mozilla firefox", "firefox nightly", "firefox developer edition"].iter().any(|b| title.strip_suffix(b).is_some_and(|t| t.is_empty() || t.trim_end().ends_with(DASHES)));
    }
    if !TOLD.contains(&program.as_str()) { return false; }
    let Some(spoken) = spoken else { return true };
    match after_browser(&spoken) {
        // Nothing, or the name of the user's profile.
        Some(rest) => !(rest.is_empty() || rest.starts_with(DASHES) && !rest.ends_with([')', '\u{ff09}'])),
        // A page in a window of its own has no browser's name, but a private one still has the word for it after the name of the page. While a
        // page asks something, its question is the name.
        None => after_browser(&title).is_some() || !title.contains(&spoken),
    }
}
/// What was written into a document, from what it held before and after.
pub fn added(before: &str, now: &str) -> String {
    let (a, b): (Vec<char>, Vec<char>) = (before.chars().collect(), now.chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    b[start..b.len() - end].iter().collect()
}

// ---- Where they are kept.

pub fn folder(app: &AppHandle) -> Result<PathBuf, String> { Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("learned")) }
/// The same folder, for the screen tools, which know only that of the controller.
fn beside(computer: &Path) -> Option<PathBuf> { Some(computer.parent()?.parent()?.join("learned")) }

/// A name that Windows takes for a file.
fn fitting(name: &str) -> Result<String, String> {
    let name: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    let name = name.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    let first = name.split('.').next().unwrap_or_default().trim().to_lowercase();
    let device = ["con", "prn", "aux", "nul"].contains(&first.as_str()) || first.len() == 4 && (first.starts_with("com") || first.starts_with("lpt")) && first.ends_with(|c: char| c.is_ascii_digit());
    if name.is_empty() || device { return Err("It needs a name, such as Weekly report.".into()); }
    Ok(name)
}
fn file(folder: &Path, name: &str) -> PathBuf { folder.join(format!("{name}.md")) }
fn name_of(file: &Path) -> String { file.file_stem().unwrap_or_default().to_string_lossy().into_owned() }
/// The name itself, or with a number if there is one of that name.
fn free(folder: &Path, name: &str) -> String {
    if !file(folder, name).exists() { return name.into(); }
    (2..).map(|n| format!("{name} {n}")).find(|n| !file(folder, n).exists()).unwrap_or_default()
}
fn guides(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))).collect()
}
/// The one with that name. Words are compared without marks, as a voice gives none.
pub fn find(folder: &Path, name: &str) -> Result<String, String> {
    let same = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let (want, all): (String, Vec<String>) = (same(name), guides(folder).iter().map(|p| name_of(p)).collect());
    if all.is_empty() { return Err("The user has not shown any task yet. They can say: watch me do this.".into()); }
    let exact: Vec<&String> = all.iter().filter(|n| same(n) == want).collect();
    let part: Vec<&String> = if exact.is_empty() { all.iter().filter(|n| !want.is_empty() && (same(n).contains(&want) || want.contains(&same(n)))).collect() } else { exact };
    match part.as_slice() {
        [one] => Ok(one.to_string()),
        [] => Err(format!("No task named {name} was shown. There are: {}.", all.join("; "))),
        many => Err(format!("Several fit: {}. Ask the user which one.", many.iter().map(|n| n.as_str()).collect::<Vec<_>>().join("; "))),
    }
}
/// The lines that are steps, without their number.
fn steps(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|l| { let l = l.trim_start(); let rest = l.trim_start_matches(|c: char| c.is_ascii_digit()); if rest.len() == l.len() { return None; } rest.strip_prefix(['.', ')']).map(str::trim) })
}
/// The names in it that send, buy or delete something, for whoever wants to run it while nobody watches.
pub fn risky(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for s in steps(text).filter(|s| !["put ", "write ", "empty "].iter().any(|w| s.to_lowercase().starts_with(w))) {
        let mut names: Vec<&str> = s.split('"').skip(1).step_by(2).take(1).collect();
        if names.is_empty() { names.push(s); }
        for n in names { if draw::risky(n) && !out.iter().any(|o| o == n) { out.push(n.into()); } }
    }
    out
}
/// All of them, the one changed last first.
pub fn list(folder: &Path) -> Vec<Value> {
    tidy(folder);
    let mut all: Vec<(u64, Value)> = guides(folder).into_iter().filter_map(|p| {
        let text = fs::read_to_string(&p).ok()?;
        let at = fs::metadata(&p).and_then(|m| m.modified()).ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Some((at, json!({ "name": name_of(&p), "steps": steps(&text).count(), "risky": risky(&text), "changed": at })))
    }).collect();
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    all.into_iter().map(|(_, v)| v).collect()
}
pub fn read(folder: &Path, name: &str) -> Result<(String, String), String> {
    let name = find(folder, name)?;
    let text = fs::read_to_string(file(folder, &name)).map_err(|e| format!("It could not be read: {e}"))?;
    Ok((name, if text.chars().count() > LONGEST { text.chars().take(LONGEST).collect() } else { text }))
}
fn write(to: &Path, text: &str) -> Result<(), String> { crate::own::put(to, text).map_err(|e| format!("It could not be written: {e}")) }
/// Keeps what was written down, under a name that is still free. Gives that name and the text.
pub fn keep(folder: &Path, name: &str, day: &str, notes: &Notes) -> Result<(String, String), String> {
    let name = fitting(name)?;
    fs::create_dir_all(folder.join("pictures")).map_err(|e| e.to_string())?;
    let name = free(folder, &name);
    let text = notes.text(&name, day);
    for s in notes.shots.iter().filter(|s| text.contains(&format!("\"{PICTURE}{}\"", s.id))) { put_shot(folder, s)?; }
    write(&file(folder, &name), &text)?;
    Ok((name, text))
}
/// Puts another text in place of the old one, which is given back.
pub fn change(folder: &Path, name: &str, text: &str) -> Result<(String, String), String> {
    if steps(text).next().is_none() { return Err("Nothing was changed: give the whole text, with every step on a line of its own that begins with its number, such as: 1. Use the button \"Save\".".into()); }
    if text.chars().count() > LONGEST { return Err("Nothing was changed: that text is too long.".into()); }
    let (name, old) = read(folder, name)?;
    write(&file(folder, &name), &format!("{}\n", text.trim()))?;
    Ok((name, old))
}
/// Gives it another name, in its first line as well. Returns the old one and the new one.
pub fn rename(folder: &Path, name: &str, to: &str) -> Result<(String, String), String> {
    let (old, to) = (find(folder, name)?, fitting(to)?);
    if old == to { return Ok((old, to)); }
    if old.to_lowercase() != to.to_lowercase() && file(folder, &to).exists() { return Err(format!("There is a task named {to} already.")); }
    fs::rename(file(folder, &old), file(folder, &to)).map_err(|e| format!("It kept its name: {e}"))?;
    if let Ok(text) = fs::read_to_string(file(folder, &to)) { if let Some(rest) = text.strip_prefix(&format!("# {old}\n")) { write(&file(folder, &to), &format!("# {to}\n{rest}"))?; } }
    Ok((old, to))
}
/// Takes it away. For a minute it can be brought back, then it is gone for good with its pictures.
pub fn remove(folder: &Path, name: &str) -> Result<String, String> {
    let name = find(folder, name)?;
    let gone = folder.join("gone");
    fs::create_dir_all(&gone).map_err(|e| e.to_string())?;
    let to = file(&gone, &name);
    let _ = fs::remove_file(&to);
    fs::rename(file(folder, &name), &to).map_err(|e| format!("It could not be deleted: {e}"))?;
    // Its age counts from now on.
    if let Ok(f) = fs::File::options().write(true).open(&to) { let _ = f.set_modified(SystemTime::now()); }
    let folder = folder.to_path_buf();
    std::thread::spawn(move || { std::thread::sleep(GONE + Duration::from_secs(1)); tidy(&folder); });
    Ok(name)
}
pub fn restore(folder: &Path, name: &str) -> Result<String, String> {
    let from = file(&folder.join("gone"), &fitting(name)?);
    if !from.exists() { return Err("It is gone for good.".into()); }
    let name = free(folder, &name_of(&from));
    fs::rename(from, file(folder, &name)).map_err(|e| format!("It could not be brought back: {e}"))?;
    Ok(name)
}
/// Clears deleted ones after their time, and pictures that no text mentions any more.
fn tidy(folder: &Path) {
    let gone = folder.join("gone");
    for f in guides(&gone) { if fs::metadata(&f).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e >= GONE)) { let _ = fs::remove_file(f); } }
    let mut texts = vec![];
    // One that cannot be read right now may mention any of them.
    for f in guides(folder).into_iter().chain(guides(&gone)) { match fs::read_to_string(f) { Ok(t) => texts.push(t), Err(_) => return } }
    for p in fs::read_dir(folder.join("pictures")).into_iter().flatten().flatten().map(|f| f.path()) {
        // One that was only just written belongs to a text that is about to be.
        let new = fs::metadata(&p).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e < GONE));
        let id = format!("{PICTURE}{}\"", name_of(&p));
        if !new && !texts.iter().any(|t| t.contains(&id)) { let _ = fs::remove_file(p); }
    }
}

// ---- Pictures of what has no name.

/// Windows gives blue before red, a picture file has it the other way round.
fn turned(pixels: &[u8]) -> Vec<u8> { pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect() }
fn put_shot(folder: &Path, s: &Shot) -> Result<(), String> {
    let at = folder.join("pictures").join(&s.id);
    let picture = image::RgbaImage::from_raw(s.wide as u32, s.high as u32, turned(&s.pixels)).ok_or("A picture has the wrong size.")?;
    picture.save_with_format(at.with_extension("png"), image::ImageFormat::Png).map_err(|e| format!("A picture could not be written: {e}"))?;
    write(&at.with_extension("json"), &json!({ "program": s.program, "size": s.size }).to_string())
}
/// The picture with that name, for the screen tools: the program it is from, how large its window was, and what to look for.
pub fn picture(computer: &Path, name: &str) -> Option<(String, [i32; 2], Patch)> {
    let id = name.strip_prefix(PICTURE)?.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit() || c == '-') { return None; }
    let at = beside(computer)?.join("pictures").join(id);
    let about: Value = serde_json::from_slice(&fs::read(at.with_extension("json")).ok()?).ok()?;
    let size = |n: usize| about["size"][n].as_i64().map(|s| s.max(1) as i32);
    let picture = image::load_from_memory(&fs::read(at.with_extension("png")).ok()?).ok()?.to_rgba8();
    let (wide, high) = (picture.width() as usize, picture.height() as usize);
    Some((about["program"].as_str()?.into(), [size(0)?, size(1)?], Patch::new(turned(&picture.into_raw()), wide, high)?))
}

// ---- What the window asks for.

#[tauri::command(async)]
pub fn lesson_list(app: AppHandle) -> Result<Vec<Value>, String> { Ok(list(&folder(&app)?)) }
#[tauri::command(async)]
pub fn lesson_read(app: AppHandle, name: String) -> Result<Value, String> { read(&folder(&app)?, &name).map(|(name, text)| json!({ "name": name, "risky": risky(&text), "text": text })) }
#[tauri::command(async)]
pub fn lesson_change(app: AppHandle, name: String, text: String) -> Result<[String; 2], String> { change(&folder(&app)?, &name, &text).map(|(n, old)| [n, old]) }
#[tauri::command(async)]
pub fn lesson_rename(app: AppHandle, name: String, to: String) -> Result<[String; 2], String> { rename(&folder(&app)?, &name, &to).map(|(a, b)| [a, b]) }
#[tauri::command(async)]
pub fn lesson_remove(app: AppHandle, name: String) -> Result<String, String> { remove(&folder(&app)?, &name) }
#[tauri::command(async)]
pub fn lesson_restore(app: AppHandle, name: String) -> Result<String, String> { restore(&folder(&app)?, &name) }
/// Opens the text in Notepad, as Windows may have no program for its kind of file.
#[tauri::command(async)]
pub fn lesson_open(app: AppHandle, name: String) -> Result<(), String> {
    let folder = folder(&app)?;
    let at = file(&folder, &find(&folder, &name)?);
    std::process::Command::new("notepad.exe").arg(at).spawn().map(drop).map_err(|e| format!("Notepad did not open: {e}"))
}

/// The window lays down here that the user has allowed it, for the tool server, which knows no settings.
pub fn allow(folder: &Path, on: bool) -> Result<(), String> {
    let at = folder.join("allowed");
    if at.exists() == on { return Ok(()); }
    if on { fs::create_dir_all(folder).and_then(|_| fs::write(at, "")).map_err(|e| e.to_string()) } else { fs::remove_file(at).map_err(|e| e.to_string()) }
}
/// Whether there is anything to do for the tools beside the first. Tasks that were shown stay of use when no more are to be shown.
fn ready(folder: &Path) -> bool { folder.join("allowed").exists() || !guides(folder).is_empty() }
/// What the model can do with them, beside its other tools for Tephra. The window carries it out, in `src/lessons.ts`. Every chat begins with
/// these words, so until the user has allowed it there is only the one that asks for that. Codex reads the list when it opens a chat.
pub fn tools() -> Vec<Value> {
    // Codex runs `tephra --own <folder>`, and the tasks lie beside that folder.
    let mut args = std::env::args_os().skip(1);
    let own = args.next().filter(|a| a == "--own").and_then(|_| args.next()).map(PathBuf::from);
    offered(own.and_then(|f| Some(f.parent()?.join("learned"))).is_some_and(|f| ready(&f)))
}
fn offered(all: bool) -> Vec<Value> {
    let words = |what: &str| json!({ "type": "string", "description": what });
    let tool = |name: &str, what: &str, args: Value, need: &[&str], looks: bool| json!({
        "name": name, "description": what,
        "inputSchema": { "type": "object", "properties": args, "required": need, "additionalProperties": false },
        "annotations": { "readOnlyHint": looks, "destructiveHint": false, "openWorldHint": false }
    });
    let mut out = vec![tool("watch_me", "For \"watch me do this\": records a task the user does themself. Call it again with end when they are done. Only on the user's own word.",
        json!({ "name": words("The task's name"), "end": { "type": "string", "enum": ["keep", "forget"] } }), &[], false)];
    if all {
        out.push(tool("learned", "Lists the tasks the user has shown, or gives the steps of one. Call it first when they ask for a job by its name.", json!({ "name": { "type": "string" } }), &[], true));
        out.push(tool("change_learned", "Changes, renames or deletes one of these, only on the user's own word.", json!({ "name": { "type": "string" }, "text": words("All steps, each on a numbered line"), "to": words("New name"), "delete": { "type": "boolean" } }), &["name"], false));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn thing(kind: &str, name: &str) -> Thing { Thing { kind: kind.into(), name: name.into(), within: String::new() } }
    fn window(id: usize, title: &str) -> Window { Window { id, program: "excel.exe".into(), title: title.into() } }
    fn put(what: Thing, value: &str) -> Deed { Deed::Put { what, value: value.into(), copied: false, add: false } }
    fn click(what: Thing, count: u32) -> Deed { Deed::Use { what, count, right: false } }
    fn place(name: &str) -> PathBuf { let f = std::env::temp_dir().join(format!("tephra-learned-{name}-{}", std::process::id())); let _ = fs::remove_dir_all(&f); f }

    #[test]
    fn a_task_reads_as_plain_steps() {
        let (mut n, book, save) = (Notes::default(), window(1, "Sales.xlsx - Excel"), window(2, "Save As"));
        n.add(&book, click(thing("cell", "B5"), 1));
        n.add(&book, put(thing("cell", "B5"), "1240"));
        n.add(&book, Deed::Turn { what: thing("check box", "Bold"), on: true });
        n.add(&book, Deed::Press("ctrl+shift+s".into()));
        n.add(&save, put(Thing { within: "File".into(), ..thing("edit", "File name:") }, "week 1.xlsx"));
        n.add(&save, click(thing("button", "Save"), 1));
        assert_eq!(n.text("Weekly report", "31 December 2026"), "# Weekly report\n\nShown on 31 December 2026. Change, add or take out lines as you like. Texts in quotes are from that day.\n\n\
            ## In excel, window \"Sales.xlsx - Excel\"\n\n1. Put \"1240\" into the cell \"B5\".\n2. Turn on the check box \"Bold\".\n3. Press ctrl+shift+s.\n\n\
            ## In excel, window \"Save As\"\n\n4. Put \"week 1.xlsx\" into the edit \"File name:\" in \"File\".\n5. Use the button \"Save\".\n");
    }
    #[test]
    fn what_a_later_step_makes_needless_goes() {
        let (mut n, w, field) = (Notes::default(), window(1, "Form"), thing("edit", "Name"));
        n.add(&w, click(thing("list item", "a.txt"), 1));
        n.add(&w, click(thing("list item", "a.txt"), 2));
        n.add(&w, click(field.clone(), 1));
        n.add(&w, Deed::Press("ctrl+v".into()));
        n.add(&w, put(field.clone(), "An"));
        n.add(&w, put(field.clone(), "Ann"));
        assert_eq!(n.deeds.iter().map(|d| d.1.clone()).collect::<Vec<_>>(), [click(thing("list item", "a.txt"), 2), Deed::Put { what: field.clone(), value: "Ann".into(), copied: true, add: false }]);
        // The same name in another window is another field.
        n.add(&window(2, "Form"), put(field, "Ben"));
        assert_eq!(n.deeds.len(), 3);
        let doc = thing("document", "Text editor");
        for words in ["Dear Ann,\n", "all is well."] { n.add(&w, Deed::Put { what: doc.clone(), value: words.into(), copied: false, add: true }); }
        assert_eq!((n.deeds.len(), n.deeds[3].1.words().as_str()), (4, "Write this into the document \"Text editor\":\n   > Dear Ann,\n   > all is well."));
    }
    #[test]
    fn nothing_private_is_written_down() {
        for yes in ["Password", "Repeat your new password:", "PIN", "Enter PIN (4 digits)", "Card number", "CVC", "Kennwort", "API key", "One-time code"] { assert!(private_name(yes), "{yes}"); }
        for no in ["Shipping address", "Pinned notes", "Secretary", "File name:", "Tangent", "Cardinal", "Eisenhauer", ""] { assert!(!private_name(no), "{no}"); }
        assert!(private_value("4111 1111 1111 1111") && private_value("5500-0000-0000-0004"));
        assert!(!private_value("4111 1111 1111 1112") && !private_value("0171 555 0187") && !private_value("1240"));
        assert!(private_window("keepassxc.exe", "x", None) && private_window("", "who knows", None));
        assert!(!private_window("excel.exe", "Sales.xlsx - Excel", None) && !private_window("code.exe", "main.rs", None));
        let (mut n, w) = (Notes::default(), window(1, "Shop"));
        n.add(&w, put(thing("edit", "Number"), "4111111111111111"));
        n.add(&w, Deed::Secret(thing("edit", "Password")));
        n.add(&w, Deed::Gap);
        n.add(&w, Deed::Gap);
        let text = n.text("Buy", "today");
        assert!(!text.contains("4111") && text.contains("1. The user fills in the edit \"Number\" themself") && text.contains("3. The user did something") && !text.contains("\n4. "), "{text}");
    }
    #[test]
    fn a_browser_window_is_private_unless_it_is_surely_not() {
        let chrome = |title: &str, spoken: &str| private_window("chrome.exe", title, Some(spoken));
        // The title of an Incognito window is that of any other. The endings are those of Chromium's own translations.
        for end in [" (Incognito)", " (anonym)", " (Navigation privée)", " (incógnito)", " (Modo anônimo)", "（シークレット モード）", " (시크릿 모드)", " (無痕模式)", " (Gizli mod)", " (Guest)", " (Isolated)", "\u{202c} (גלישה בסתר)"] {
            assert!(chrome("My bank - Google Chrome", &format!("My bank - Google Chrome{end}")), "{end}");
            assert!(chrome("My bank", &format!("My bank{end}")), "an app window, {end}");
        }
        assert!(private_window("brave.exe", "My bank - Brave", Some("My bank - Brave (Private)")) && private_window("chrome.exe", "내 은행 - Chrome", Some("내 은행 - Chrome (시크릿 모드)")));
        assert!(chrome("My bank - Google Chrome", "My bank - Google Chrome Beta (Incognito)"));
        // It does not say, or it says the question of a page instead.
        assert!(private_window("chrome.exe", "My bank - Google Chrome", None) && chrome("My bank - Google Chrome", "") && chrome("My bank - Google Chrome", "Sign in"));
        for (title, spoken) in [("Orders - Google Chrome", "Orders - Google Chrome"), ("Orders - Google Chrome", "Orders - Audio playing - Google Chrome - Ann"), ("Orders (3) - Google Chrome", "Orders (3) - Google Chrome Beta"), ("Orders (3)", "Orders (3)")] { assert!(!chrome(title, spoken), "{spoken}"); }
        let edge = |title: &str, spoken: &str| private_window("msedge.exe", title, Some(spoken));
        assert!(edge("My bank - [InPrivate] - Microsoft\u{200b} Edge", "My bank - [InPrivate] - Microsoft\u{200b} Edge") && edge("My bank - Microsoft\u{200b} Edge", "My bank - Microsoft Edge (InPrivate)") && edge("My bank", "My bank (InPrivate)"));
        assert!(!edge("Orders - Profile 1 - Microsoft\u{200b} Edge", "Orders - Microsoft Edge") && !edge("Orders", "Orders"));
        let fox = |title: &str| private_window("firefox.exe", title, None);
        for t in ["My bank — Mozilla Firefox Private Browsing", "My bank — Navigation privée de Mozilla Firefox", "My bank — Приватный просмотр Mozilla Firefox", "My bank — Mozilla Firefox-privénavigatie", "My bank — Mozilla Firefox — tryb prywatny", "My bank - Tor Browser", "Library"] { assert!(fox(t), "{t}"); }
        assert!(!fox("Orders — Mozilla Firefox") && !fox("Mozilla Firefox") && !fox("Orders — Firefox Developer Edition"));
        assert!(private_window("opera.exe", "My bank - Opera", Some("My bank - Opera")) && private_window("vivaldi.exe", "My bank - Vivaldi", None));
    }
    #[test]
    fn a_chat_starts_with_little_until_it_is_allowed() {
        let long = |all: &[Value]| all.iter().map(|t| t["name"].as_str().unwrap().len() + t["description"].as_str().unwrap().len() + t["inputSchema"].to_string().len()).sum::<usize>();
        let (few, all) = (offered(false), offered(true));
        assert_eq!((few.len(), all.len(), &few[0]), (1, 3, &all[0]), "the first is the same in both");
        assert!(long(&few) < 400 && long(&all) < 1050, "{} and {}", long(&few), long(&all));
        let f = place("allowed");
        assert!(!ready(&f));
        allow(&f, true).unwrap();
        assert!(ready(&f));
        allow(&f, false).unwrap();
        assert!(!ready(&f));
        fs::write(f.join("Report.md"), "1. Press f5.").unwrap();
        assert!(ready(&f), "what was shown before can still be asked for");
        fs::remove_dir_all(f).unwrap();
    }
    #[test]
    fn only_what_was_written_is_taken_from_a_document() {
        assert_eq!(added("Dear Ann,\n\nBye", "Dear Ann,\nsee you at 5.\nBye"), "see you at 5.");
        assert_eq!((added("", "all"), added("same", "same"), added("abc", "ac"), added("aa", "aaa")), ("all".into(), String::new(), String::new(), "a".into()));
        assert_eq!(added("Total: 10 €", "Total: 25 €"), "25");
    }
    #[test]
    fn it_can_be_read_changed_renamed_and_deleted() {
        let f = place("keep");
        let mut n = Notes::default();
        n.add(&window(1, "Mail"), click(thing("button", "Send"), 1));
        assert_eq!(keep(&f, "Weekly: report?", "today", &n).unwrap().0, "Weekly report");
        assert_eq!(keep(&f, "weekly report", "today", &n).unwrap().0, "weekly report 2", "an older one is never written over");
        remove(&f, "weekly report 2").unwrap();
        assert_eq!(read(&f, "the weekly report").unwrap().0, "Weekly report");
        assert_eq!(list(&f), [json!({ "name": "Weekly report", "steps": 1, "risky": ["Send"], "changed": list(&f)[0]["changed"] })]);
        assert!(change(&f, "weekly", "no steps").is_err());
        change(&f, "weekly", "# Weekly report\n1. Use the button \"Next\".\n2) Look at it.").unwrap();
        assert_eq!((list(&f)[0]["steps"].as_u64(), list(&f)[0]["risky"].as_array().unwrap().len()), (Some(2), 0));
        assert_eq!(rename(&f, "weekly", "Month/end").unwrap().1, "Month end");
        assert!(read(&f, "month end").unwrap().1.starts_with("# Month end\n"));
        remove(&f, "month end").unwrap();
        assert!(read(&f, "month end").is_err());
        assert_eq!(restore(&f, "Month end").unwrap(), "Month end");
        assert!(read(&f, "month end").is_ok());
        for bad in ["", "..", "con", "LPT1.txt", "///"] { assert!(fitting(bad).is_err(), "{bad}"); }
        assert!(!fitting("..\\..\\x").unwrap().contains(['\\', '/']));
        fs::remove_dir_all(f).unwrap();
    }
    #[test]
    fn a_picture_comes_back_as_it_was() {
        let f = place("shot").join("local");
        let (wide, high) = (40, 24);
        let pixels: Vec<u8> = (0..wide * high).flat_map(|n| if n % 40 < 12 { [200, 40, 10, 255] } else { [240, 240, 240, 255] }).collect();
        let mut n = Notes::default();
        n.add(&window(1, "Game"), Deed::Look { picture: Some("17-1".into()), kind: "pane".into(), place: "upper left".into(), count: 1, right: false });
        n.shots.push(Shot { id: "17-1".into(), program: "game.exe".into(), size: [800, 600], wide, high, pixels: pixels.clone() });
        n.shots.push(Shot { id: "17-2".into(), program: "game.exe".into(), size: [800, 600], wide, high, pixels: pixels.clone() });
        let (_, text) = keep(&f.join("learned"), "Start", "today", &n).unwrap();
        assert!(text.contains("the picture \"learned 17-1\" shows, a pane without a name in the upper left of the window"), "{text}");
        let computer = f.join("computer").join("v1");
        let (program, size, patch) = picture(&computer, "learned 17-1").unwrap();
        assert_eq!((program.as_str(), size, patch.parts()), ("game.exe", [800, 600], (40, 24, pixels.as_slice())));
        assert!(picture(&computer, "learned 17-2").is_none(), "one that no step names is not written");
        assert!(picture(&computer, "learned ../x").is_none() && picture(&computer, "Save").is_none());
        fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }
}
