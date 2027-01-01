//! Keeps a copy of a file from before the model changes it, so that its work can be undone.
//!
//! Three programs write here, one at a time: the check before every command (`--guard`), the tools for the screen
//! (`--computer`) and the window. Each request of the user has one list, named after the turn in Codex. It says for every
//! file how it was before and how the model left it. What differs from that later was not the model, and is never written
//! over without a question. The copies themselves are named after their content, so the same one is kept only once.
use crate::held::{self, Held, Trouble};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::Channel;

/// A larger file is not copied. That it was changed is still known, and told.
const BIGGEST: u64 = 100 << 20;
/// What may be copied at once before a command, and how long that and looking through the folder may take.
const AT_ONCE: u64 = 200 << 20;
const COPYING: Duration = Duration::from_secs(2);
const LOOKING: Duration = Duration::from_millis(1500);
/// In a folder with more files only those directly in it are watched, and those a command names.
const MANY: usize = 5000;
/// What all copies may take, and how old they get.
const MOST: u64 = 500 << 20;
const OLDEST: u64 = 14 * 24 * 3600 * SECOND;
/// Windows counts time in steps of 100 nanoseconds.
const SECOND: u64 = 10_000_000;
/// A program may write a moment after the click that told it to.
const LATE: u64 = 3 * SECOND;
/// Times in files may be this much behind the clock.
const BEHIND: u64 = SECOND / 20;
/// So long a click waits for the copy at most. After that the copy comes late, and counts only if nothing was written yet.
const WAITS: Duration = Duration::from_millis(40);
/// Folders that programs fill and empty by themselves.
const LEFT_OUT: [&str; 9] = [".git", "node_modules", "__pycache__", ".venv", "venv", ".next", "$recycle.bin", "system volume information", "appdata"];

/// How a file was at one moment. Without a sum its content is not known, only its size and times.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State { size: u64, written: u64, made: u64, #[serde(default, skip_serializing_if = "Option::is_none")] sum: Option<String>,
    /// It was written only just before this look. Windows' clock goes in steps of up to 16 ms, so one more change may bear the same time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] fresh: bool }
impl State {
    fn of(m: &Metadata) -> Self { State { size: m.file_size(), written: m.last_write_time(), made: m.creation_time(), sum: None, fresh: m.last_write_time() + SECOND / 10 > now() } }
    fn alike(&self, now: &State) -> bool { (self.size, self.written, self.made) == (now.size, now.written, now.made) }
    /// Whether the content is the same for certain, without reading it.
    fn untouched(&self, now: &State) -> bool { !self.fresh && self.alike(now) }
}
/// Whether the content is the same, also after a move to another drive, which changes when the file was made.
fn matches(a: &State, b: &State) -> bool { match (&a.sum, &b.sum) { (Some(x), Some(y)) => x == y, _ => (a.size, a.written) == (b.size, b.written) } }
/// Whether both are the same content. A file that is not there is the same as another that is not.
fn same(a: &Option<State>, b: &Option<State>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => match (&a.sum, &b.sum) { (Some(x), Some(y)) => x == y, _ => a.alike(b) },
        _ => false,
    }
}

/// Why it is not certain that putting a file back takes only the model's work away.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Doubt {
    /// It was changed after the model, or between two of its steps.
    Others,
    /// It changed while a command ran that does not name it, so it may be the user's own work.
    Meanwhile,
    /// It was open with changes that were not saved, so the copy does not hold them.
    Unsaved,
    /// The window shows this name, but could hold another file of that name.
    Name,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Entry { path: PathBuf, before: Option<State>, now: Option<State>, changed: bool, #[serde(skip_serializing_if = "Option::is_none")] doubt: Option<Doubt>,
    /// Whether a command names it, or a window holds it for certain.
    named: bool, /** Whether it was changed in a window. */ window: bool,
    /// Whether the model typed its whole path into a window, such as the one for saving.
    typed: bool,
    /// How it was right before it vanished, by which it is known again elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")] last: Option<State>,
    /// It was moved here from there.
    #[serde(skip_serializing_if = "Option::is_none")] came: Option<PathBuf>,
    /// It came during the work but is older than that, so it existed before, in a place that is not known.
    old: bool }

/// What one request did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Turn {
    turn: String, session: String, began: u64,
    files: BTreeMap<String, Entry>,
    /// The folders in which commands ran, and whether what is in their folders is watched too.
    roots: BTreeMap<PathBuf, bool>,
    folders: BTreeSet<PathBuf>, made: BTreeSet<PathBuf>,
    /// What went elsewhere, by the names of the buttons, and windows whose file is not known.
    gone: BTreeSet<String>, unknown: BTreeSet<String>,
    /// Windows the model wrote in without the file on the disk having changed, and that file.
    open: BTreeMap<String, String>,
    /// Since when commands run, and when the model last began and ended something in a window.
    busy: Option<u64>, acted: (u64, u64),
    over: bool, undone: bool,
    /// The requests this one undid. Undoing it does their work again.
    undoes: Vec<String>,
}

/// Why something new is not removed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stay {
    /// It is older than the work, so it was somewhere before.
    Older,
    /// A file is gone of which there is no copy, and this may be it.
    Unsure,
}
#[derive(Debug, Default, Serialize)]
pub struct Report {
    /// The list of this undoing itself, with which it is taken back.
    id: Option<String>,
    back: Vec<PathBuf>, removed: Vec<PathBuf>,
    asks: Vec<(PathBuf, Doubt)>,
    /// Open in a program, which would write its own version over it, and whether that has changes that are not saved.
    held: Vec<(PathBuf, String, bool)>,
    /// Changed, but there is no copy.
    lost: Vec<PathBuf>, failed: Vec<(PathBuf, String)>, stay: Vec<(PathBuf, Stay)>,
    gone: BTreeSet<String>, unknown: BTreeSet<String>, open: Vec<String>,
    /// Where commands ran. What they changed elsewhere is not known.
    commands: Vec<PathBuf>,
}

/// Whose work it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Who { pub session: String, pub turn: String }
impl Who {
    pub fn new(session: Option<&str>, turn: Option<&str>) -> Option<Self> { turn.filter(|t| named(t)).map(|t| Who { session: session.unwrap_or_default().into(), turn: t.into() }) }
    /// From what Codex sends along with every call of a tool.
    pub fn of(params: &Value) -> Option<Self> { let m = &params["_meta"]["x-codex-turn-metadata"]; Who::new(m["session_id"].as_str(), m["turn_id"].as_str()) }
}
fn named(id: &str) -> bool { !id.is_empty() && id.len() < 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') }

pub fn now() -> u64 { (SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) + 11_644_473_600_000) * 10_000 }
/// Windows does not tell large letters from small ones in names.
fn key(path: &Path) -> String { path.to_string_lossy().replace('/', "\\").to_lowercase() }
fn hex(bytes: impl AsRef<[u8]>) -> String { bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect() }
fn look(path: &Path) -> Option<State> { fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| State::of(&m)) }
/// A file that is only in the cloud would be fetched by reading it.
fn elsewhere(path: &Path) -> bool { const OFFLINE: u32 = 0x1000; const RECALL: u32 = 0x40_0000 | 0x4_0000; fs::metadata(path).is_ok_and(|m| m.file_attributes() & (OFFLINE | RECALL) != 0) }
fn sum_of(from: &mut impl Read) -> io::Result<String> {
    let (mut sum, mut part) = (Sha256::new(), vec![0; 1 << 16]);
    loop { match from.read(&mut part)? { 0 => return Ok(hex(sum.finalize())), n => sum.update(&part[..n]) } }
}
/// How a file is now, with its content, unless it is too large to read it each time.
fn whole(path: &Path) -> Option<State> {
    let mut state = look(path)?;
    if state.size <= BIGGEST && !elsewhere(path) { state.sum = File::open(path).and_then(|mut f| sum_of(&mut f)).ok(); }
    Some(state)
}
/// How a file is now. If its size and times are those of `last`, so is its content.
fn against(path: &Path, last: &Option<State>) -> Option<State> {
    let now = look(path)?;
    match last { Some(l) if l.untouched(&now) => last.clone(), _ => whole(path) }
}

/// The files and folders below a folder. None if there are too many, or it takes too long.
fn walk(root: &Path, deep: bool) -> Option<(Vec<(PathBuf, State)>, BTreeSet<PathBuf>)> {
    let (began, mut files, mut folders, mut next) = (Instant::now(), vec![], BTreeSet::new(), vec![root.to_path_buf()]);
    while let Some(folder) = next.pop() {
        for f in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(m) = f.metadata() else { continue };
            // A link may lead anywhere, and back.
            if m.file_type().is_symlink() { continue; }
            if m.is_file() { files.push((f.path(), State::of(&m))); }
            else if m.is_dir() {
                let name = f.file_name().to_string_lossy().to_lowercase();
                if LEFT_OUT.contains(&name.as_str()) || name == "target" && folder.join("Cargo.toml").is_file() { continue; }
                folders.insert(f.path());
                if deep { next.push(f.path()); }
            }
            if files.len() + folders.len() > MANY || began.elapsed() > LOOKING { return None; }
        }
    }
    Some((files, folders))
}

/// How much may still be copied, and until when.
struct Budget { bytes: u64, until: Instant }
impl Budget {
    fn new() -> Self { Budget { bytes: AT_ONCE, until: Instant::now() + COPYING } }
    fn takes(&mut self, size: u64) -> bool { if size > BIGGEST || size > self.bytes || Instant::now() > self.until { return false; } self.bytes -= size; true }
}

pub struct Store { root: PathBuf }
impl Store {
    pub fn new(root: PathBuf) -> Self { Store { root } }
    /// The folder of the program with this name in `tauri.conf.json`, as two of the three have no window to ask.
    pub fn own() -> Option<Self> { Some(Store::new(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("com.summonlabs.tephra").join("undo"))) }

    fn switch(&self) -> PathBuf { self.root.join("off") }
    pub fn off(&self) -> bool { self.switch().exists() }
    fn copy(&self, sum: &str) -> PathBuf { self.root.join("files").join(sum) }
    fn list(&self, turn: &str) -> PathBuf { self.root.join("turns").join(turn).with_extension("json") }

    /// One at a time. None if another one does not come to an end.
    fn alone<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        for folder in ["files", "turns"] { fs::create_dir_all(self.root.join(folder)).ok()?; }
        let lock = OpenOptions::new().create(true).truncate(false).write(true).open(self.root.join("lock")).ok()?;
        let began = Instant::now();
        while lock.try_lock().is_err() { if began.elapsed() > Duration::from_secs(4) { return None; } std::thread::sleep(Duration::from_millis(10)); }
        let done = f();
        let _ = lock.unlock();
        Some(done)
    }
    fn write(&self, to: &Path, bytes: &[u8]) -> io::Result<()> {
        let part = to.with_extension("part");
        fs::write(&part, bytes)?;
        fs::rename(part, to)
    }
    fn load(&self, turn: &str) -> Option<Turn> { serde_json::from_slice(&fs::read(self.list(turn)).ok()?).ok() }
    fn save(&self, t: &Turn) { if let Ok(words) = serde_json::to_vec(t) { let _ = self.write(&self.list(&t.turn), &words); } }
    fn all(&self) -> Vec<Turn> {
        let mut all: Vec<Turn> = fs::read_dir(self.root.join("turns")).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .filter_map(|f| serde_json::from_slice(&fs::read(f.path()).ok()?).ok()).collect();
        all.sort_by_key(|t| t.began);
        all
    }
    fn begin(&self, w: &Who) -> Turn { self.load(&w.turn).unwrap_or_else(|| Turn { turn: w.turn.clone(), session: w.session.clone(), began: now(), ..Default::default() }) }
    /// Files whose content was read before, so that a folder is not read again for every request.
    fn known(&self) -> HashMap<String, State> { fs::read(self.root.join("known.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

    /// Copies a file, if that is not too much. Its state then has a sum.
    fn take(&self, path: &Path, state: &mut State, known: &mut HashMap<String, State>, left: &mut Budget) {
        let name = key(path);
        if let Some(k) = known.get(&name).filter(|k| k.untouched(state) && k.sum.as_ref().is_some_and(|s| self.copy(s).is_file())) { state.sum = k.sum.clone(); return; }
        if elsewhere(path) || !left.takes(state.size) { return; }
        for _ in 0..3 {
            let Ok(bytes) = fs::read(path) else { return };
            // Somebody may write in it at this very moment.
            let Some(after) = look(path) else { return };
            if !state.alike(&after) || bytes.len() as u64 != after.size { *state = after; continue; }
            let sum = hex(Sha256::digest(&bytes));
            if !self.copy(&sum).is_file() && self.write(&self.copy(&sum), &bytes).is_err() { return; }
            state.sum = Some(sum);
            known.insert(name, state.clone());
            return;
        }
    }
    /// From now on it is known how this file is. `state` is what the folder says of it, if that was asked already.
    fn watch(&self, t: &mut Turn, path: &Path, state: Option<State>, named: bool, known: &mut HashMap<String, State>, left: &mut Budget) {
        let (acted, name) = (t.acted, key(path));
        let Some(e) = t.files.get_mut(&name) else {
            let mut before = state.or_else(|| look(path));
            if let Some(s) = &mut before { self.take(path, s, known, left); }
            t.files.insert(name, Entry { path: path.into(), now: before.clone(), before, named, ..Default::default() });
            return;
        };
        e.named |= named;
        let now = against(path, &e.now);
        if same(&now, &e.now) { return; }
        if e.window && now.as_ref().is_some_and(|n| n.written >= acted.0 && n.written <= acted.1 + LATE) { (e.changed, e.now) = (true, now); return; }
        // The user changed it. If the model has not touched it yet, theirs is what has to come back.
        if e.changed { e.doubt = Some(Doubt::Others); } else {
            e.before = look(path);
            if let Some(s) = &mut e.before { self.take(path, s, known, left); }
        }
        e.now = if e.changed { now } else { e.before.clone() };
    }
    /// Finds what is different since the last look, and holds it to be the model's work. What is not named may be the user's as well.
    /// `around` says whether files count that were not known before.
    fn settle(&self, t: &mut Turn, doubt: Option<Doubt>, around: bool) {
        let (since, mut arrived) = (t.busy.unwrap_or(0), vec![]);
        for (name, e) in &mut t.files {
            let now = against(&e.path, &e.now);
            if same(&now, &e.now) { e.now = now; continue; }
            if now.is_none() { e.last = e.now.clone(); }
            if e.now.is_none() { (e.came, e.old) = (None, false); arrived.push(name.clone()); }
            (e.changed, e.now) = (true, now);
            e.doubt = e.doubt.or(doubt).or((!e.named).then_some(Doubt::Meanwhile));
        }
        for (root, deep) in if around { t.roots.clone() } else { Default::default() } {
            let Some((mut files, folders)) = walk(&root, deep) else { continue };
            let fresh: Vec<_> = folders.difference(&t.folders).cloned().collect();
            // In a folder with too many files a new one inside is looked through all the same, as things are often moved into it.
            if !deep { files.extend(fresh.iter().filter_map(|f| walk(f, true)).flat_map(|f| f.0)); }
            for (path, state) in files {
                let name = key(&path);
                if t.files.contains_key(&name) { continue; }
                let now = whole(&path).or(Some(state));
                t.files.insert(name.clone(), Entry { path, now, changed: true, doubt: doubt.or(Some(Doubt::Meanwhile)), ..Default::default() });
                arrived.push(name);
            }
            t.folders.extend(fresh.iter().cloned());
            t.made.extend(fresh);
        }
        for name in arrived {
            let Some(e) = t.files.get(&name).filter(|e| e.before.is_none()) else { continue };
            let Some(now) = &e.now else { continue };
            let made = now.made + BEHIND >= since;
            // A copy of a file that is still there may go again. Anything else that is older than the command was somewhere before.
            let twin = made && t.files.iter().any(|(k, o)| *k != name && o.before.is_some() && same(&o.before, &o.now) && o.now.as_ref().is_some_and(|n| n.sum.is_some() && n.sum == now.sum));
            let old = !twin && !(made && now.written + BEHIND >= since);
            if let Some(e) = t.files.get_mut(&name) { e.old = old; }
        }
        Self::pair(t);
        t.busy = None;
    }
    /// Finds files again that vanished from one place and came up at another. Only where there is no choice between two.
    fn pair(t: &mut Turn) {
        let file = |k: &str| k.rsplit('\\').next().unwrap_or(k).to_string();
        // Some drives count time in steps of two seconds.
        let fits = |a: &State, b: &State| a.size == b.size && (a.written == b.written || a.sum.is_some() && a.sum == b.sum && a.written.abs_diff(b.written) <= 2 * SECOND) && matches(a, b);
        for by_name in [true, false] {
            let gone: Vec<(String, State)> = t.files.iter().filter(|(_, e)| e.now.is_none()).filter_map(|(k, e)| Some((k.clone(), e.last.clone()?))).collect();
            if gone.is_empty() { return; }
            let mut sizes: HashMap<u64, Vec<usize>> = HashMap::new();
            for (n, g) in gone.iter().enumerate() { sizes.entry(g.1.size).or_default().push(n); }
            let (mut found, mut times) = (vec![], vec![0; gone.len()]);
            for (k, e) in t.files.iter().filter(|(_, e)| e.changed && e.came.is_none()) {
                let Some(now) = &e.now else { continue };
                let hits: Vec<usize> = sizes.get(&now.size).into_iter().flatten().copied().filter(|n| fits(&gone[*n].1, now) && (!by_name || file(&gone[*n].0) == file(k))).collect();
                for n in &hits { times[*n] += 1; }
                if let [one] = hits.as_slice() { found.push((k.clone(), *one)); }
            }
            for (k, n) in found.into_iter().filter(|(_, n)| times[*n] == 1) {
                let Some(from) = t.files.get_mut(&gone[n].0) else { continue };
                from.last = None;
                // What was made or moved there by the model itself keeps its first place.
                let came = from.came.clone().or(from.before.is_some().then(|| from.path.clone()));
                let (old, doubt) = (from.before.is_none() && from.old, from.doubt);
                let Some(to) = t.files.get_mut(&k) else { continue };
                (to.came, to.old) = (came, old);
                if matches!(to.doubt, None | Some(Doubt::Meanwhile)) { to.doubt = doubt; }
            }
        }
    }

    /// Before a command or a patch.
    pub fn before(&self, w: &Who, files: &[PathBuf], folders: &[PathBuf], command: bool) {
        if self.off() { return; }
        let began = Instant::now();
        self.alone(|| {
            let (mut t, mut known, mut left) = (self.begin(w), self.known(), Budget::new());
            if t.over { return; }
            // The end of the last one may be told only after the next has begun.
            if t.busy.is_some() { self.settle(&mut t, None, true); }
            for e in t.files.values_mut() { e.named = false; }
            for f in files { self.watch(&mut t, f, None, true, &mut known, &mut left); }
            // The outer ones come first. One inside is looked through with it, unless it has too many files for that.
            let (mut folders, mut whole_ones): (Vec<&PathBuf>, Vec<&PathBuf>) = (folders.iter().collect(), vec![]);
            folders.sort_by_key(|f| f.components().count());
            for root in folders.into_iter().take(8) {
                if began.elapsed() > 2 * COPYING { break; }
                if whole_ones.iter().any(|w| root.starts_with(w)) { continue; }
                let deep = t.roots.get(root).copied().unwrap_or(true);
                let (deep, found) = match walk(root, deep) { Some(f) => (deep, Some(f)), None => (false, walk(root, false)) };
                let Some((mut files, below)) = found else { continue };
                files.sort_by_key(|f| f.1.size);
                for (path, state) in files { self.watch(&mut t, &path, Some(state), false, &mut known, &mut left); }
                t.folders.extend(below);
                t.roots.insert(root.clone(), deep);
                if deep { whole_ones.push(root); }
            }
            t.busy = Some(now());
            if !command && t.files.is_empty() { return; }
            self.save(&t);
            if known.len() > 4 * MANY { known.clear(); }
            if let Ok(words) = serde_json::to_vec(&known) { let _ = self.write(&self.root.join("known.json"), &words); }
        });
    }
    /// After a command or a patch.
    pub fn after(&self, turn: &str) {
        if !named(turn) || !self.list(turn).is_file() { return; }
        self.alone(|| if let Some(mut t) = self.load(turn).filter(|t| !t.over && t.busy.is_some()) { self.settle(&mut t, None, true); self.save(&t); });
    }

    /// Before something is done in a window that holds a file, or may hold one of these. `also` are files whose whole path the model
    /// is about to type. If this comes late, after `since`, a file that was written meanwhile has no copy, and that is noted.
    fn act(&self, w: &Who, held: &Held, also: &[PathBuf], since: u64) {
        if self.off() { return; }
        let unsaved = matches!(held, Held::File { unsaved: true, .. } | Held::Perhaps { unsaved: true, .. });
        self.alone(|| {
            let (mut t, mut known, mut left) = (self.begin(w), HashMap::new(), Budget::new());
            if t.over { return; }
            for (f, sure, typed) in held.paths().into_iter().map(|(f, sure)| (f, sure, false)).chain(also.iter().map(|f| (f.clone(), true, true))) {
                let (name, new) = (key(&f), !t.files.contains_key(&key(&f)));
                // It comes too late, and what was there in between is not known.
                if let Some(e) = t.files.get_mut(&name).filter(|_| look(&f).is_some_and(|s| s.written >= since)) { e.doubt = e.doubt.or(Some(Doubt::Others)); continue; }
                self.watch(&mut t, &f, None, sure, &mut known, &mut left);
                // What the model itself wrote there in an earlier request and did not save is not the user's.
                let mine = || self.all().iter().filter(|o| o.session == w.session && o.turn != w.turn).any(|o| o.open.values().any(|p| *p == name));
                let unsaved = new && unsaved && !typed && !mine();
                let Some(e) = t.files.get_mut(&name) else { continue };
                e.typed |= typed;
                if unsaved { e.doubt = Some(Doubt::Unsaved); }
                if new && e.before.as_ref().is_some_and(|b| b.written >= since) { (e.before, e.changed, e.window) = (Some(State::default()), true, true); }
            }
            t.acted.0 = since;
            self.save(&t);
        });
    }
    /// After it. `was` and `is` say what the window held before and after, and `shows` tells whether the text in the window is that
    /// of a file, if that can be known.
    fn acted(&self, d: &Deed, was: &Held, is: &Held, shows: impl Fn(&Path) -> Option<bool>) {
        if self.off() { return; }
        self.alone(|| {
            let mut t = self.begin(&d.who);
            if t.over { return; }
            t.acted.0 = d.since;
            let (mut known, mut left, mut saved) = (HashMap::new(), Budget::new(), false);
            let typed: Vec<_> = t.files.values().filter(|e| e.typed).map(|e| (e.path.clone(), true)).collect();
            for (path, sure) in was.paths().into_iter().chain(is.paths()).chain(typed) {
                let name = key(&path);
                let Some(e) = t.files.get_mut(&name) else {
                    let Some(state) = whole(&path) else { continue };
                    // It was opened, saved under a new name, or written over another file of which there is no copy.
                    if state.written + BEHIND < d.since { self.watch(&mut t, &path, None, sure, &mut known, &mut left); continue; }
                    let before = (state.made < d.since).then(State::default);
                    let doubt = (!sure && shows(&path) != Some(true)).then_some(Doubt::Name);
                    t.files.insert(name, Entry { path, before, now: Some(state), changed: true, doubt, named: sure, window: true, ..Default::default() });
                    saved = true;
                    continue;
                };
                e.window = true;
                let now = against(&path, &e.now);
                if same(&now, &e.now) { continue; }
                // Written before this began, so by somebody else.
                if now.as_ref().is_some_and(|n| n.written + BEHIND < d.since) { self.watch(&mut t, &path, None, sure, &mut known, &mut left); continue; }
                (e.changed, e.now, saved) = (true, now, true);
                if !sure && e.doubt.is_none() && shows(&path) != Some(true) { e.doubt = Some(Doubt::Name); }
            }
            let file = is.paths().first().map(|(p, _)| key(p)).unwrap_or_default();
            if saved { t.open.retain(|_, p| *p != file); }
            else if d.wrote && !file.is_empty() { t.open.insert(d.title.clone(), file); }
            if *is == Held::Unknown && d.wrote { t.unknown.insert(d.title.clone()); }
            // A name without a folder that was typed for saving. Whether it was written over a file shows only if that is seen afterwards.
            t.unknown.extend(d.names.iter().cloned());
            let seen: Vec<String> = is.paths().iter().map(|(p, _)| p).chain(t.files.values().filter(|e| e.changed).map(|e| &e.path)).flat_map(|p| [p.file_name(), p.file_stem()]).flatten().map(|n| n.to_string_lossy().to_lowercase()).collect();
            t.unknown.retain(|u| !seen.contains(&u.to_lowercase()));
            // What is deleted in a file comes back with the file. What is sent does not.
            let has_file = !was.paths().is_empty() || !is.paths().is_empty();
            t.gone.extend(d.gone.iter().filter(|g| !has_file || !removes(g)).map(|g| format!("{g} in {}", d.title)));
            t.acted.1 = now();
            self.save(&t);
        });
    }

    /// The request is done. Only what changed is kept.
    pub fn over(&self, turn: &str) {
        if !named(turn) || !self.list(turn).is_file() { return; }
        self.alone(|| {
            let Some(mut t) = self.load(turn).filter(|t| !t.over) else { return };
            if t.busy.is_some() { self.settle(&mut t, None, true); }
            self.close(&mut t);
            self.clear(false);
        });
    }
    fn close(&self, t: &mut Turn) {
        let late = |e: &Entry| e.window && look(&e.path).is_some_and(|n| n.written >= t.acted.0 && (t.acted.1 < t.acted.0 || n.written <= t.acted.1 + LATE));
        let moved: Vec<String> = t.files.iter().filter(|(_, e)| late(e)).map(|(k, _)| k.clone()).collect();
        for k in moved { if let Some(e) = t.files.get_mut(&k) { let now = against(&e.path, &e.now); if !same(&now, &e.now) { (e.changed, e.now) = (true, now); } } }
        t.files.retain(|_, e| e.changed);
        t.folders.clear();
        (t.over, t.busy) = (true, None);
        if t.files.is_empty() && t.gone.is_empty() && t.open.is_empty() && t.unknown.is_empty() { let _ = fs::remove_file(self.list(&t.turn)); } else { self.save(t); }
    }
    /// At the start of the engine: what was cut off is brought to its end. Who changed a file since then is not known, and what came
    /// into the folder since then is not the model's.
    pub fn mend(&self) {
        if !self.root.is_dir() { return; }
        self.alone(|| {
            for mut t in self.all().into_iter().filter(|t| !t.over) { self.settle(&mut t, Some(Doubt::Others), false); self.close(&mut t); }
            self.clear(true);
        });
    }
    /// Removes what is too old or too much, the oldest first, and copies that no list names.
    fn clear(&self, unused: bool) {
        let (mut all, old) = (self.all(), now().saturating_sub(OLDEST));
        let sizes: HashMap<String, u64> = fs::read_dir(self.root.join("files")).into_iter().flatten().flatten().filter_map(|f| Some((f.file_name().into_string().ok()?, f.metadata().ok()?.len()))).collect();
        let sums = |all: &[Turn]| all.iter().flat_map(|t| t.files.values()).filter_map(|e| e.before.as_ref()?.sum.clone()).collect::<HashSet<String>>();
        let size = |sums: &HashSet<String>| sums.iter().filter_map(|s| sizes.get(s)).sum::<u64>();
        while let Some(n) = all.iter().position(|t| t.over) {
            if all[n].began >= old && size(&sums(&all)) <= MOST { break; }
            let _ = fs::remove_file(self.list(&all.remove(n).turn));
        }
        // Copies of what did not change make the next request faster, as long as there is room.
        if !unused && sizes.values().sum::<u64>() <= MOST { return; }
        let used = sums(&all);
        for name in sizes.keys().filter(|n| !used.contains(*n)) { let _ = fs::remove_file(self.root.join("files").join(name)); }
    }

    /// What can be undone, for the window: the newest last.
    pub fn told(&self) -> Value {
        let there = |s: &Option<State>| s.as_ref().is_none_or(|s| s.sum.as_ref().is_some_and(|s| self.copy(s).is_file()));
        let moved = |t: &Turn, e: &Entry| t.files.values().any(|o| o.came.as_ref() == Some(&e.path) && o.now.is_some());
        let turns: Vec<Value> = if self.root.is_dir() { self.all() } else { vec![] }.iter().map(|t| json!({
            "turn": t.turn, "session": t.session, "began": (t.began / 10_000).saturating_sub(11_644_473_600_000), "over": t.over, "undone": t.undone, "undoes": t.undoes,
            "gone": t.gone, "unknown": t.unknown, "open": t.open.keys().collect::<Vec<_>>(),
            "files": t.files.values().filter(|e| e.changed && !same(&e.before, &e.now) && !(e.now.is_none() && moved(t, *e))).map(|e| json!({ "path": e.path, "kind": if e.came.is_some() { "moved" } else if e.before.is_none() { "new" } else if e.now.is_none() { "deleted" } else { "changed" }, "kept": there(&e.before) })).collect::<Vec<_>>(),
        })).collect();
        let size: u64 = fs::read_dir(self.root.join("files")).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
        json!({ "on": !self.off(), "size": size, "turns": turns })
    }
    /// Removes the copies of one request, or all.
    pub fn forget(&self, turn: Option<&str>) {
        self.alone(|| {
            match turn {
                Some(t) if named(t) => { let _ = fs::remove_file(self.list(t)); }
                Some(_) => return,
                // A request under way starts a new list with its next step.
                None => { for t in self.all() { let _ = fs::remove_file(self.list(&t.turn)); } let _ = fs::remove_file(self.root.join("known.json")); }
            }
            self.clear(true);
        });
    }

    /// Puts back how the files were before these requests, which count as one. `anyway` is the yes of the user to what was
    /// asked. `let_go` carries out a change once no program has the file open.
    pub fn undo(&self, turns: &[String], anyway: bool, let_go: &dyn Fn(&Path, &mut dyn FnMut() -> Result<(), Trouble>) -> Result<(), Trouble>) -> Result<Report, String> {
        self.alone(|| {
            let mut list: Vec<Turn> = turns.iter().filter(|t| named(t)).filter_map(|t| self.load(t)).filter(|t| !t.undone).collect();
            list.sort_by_key(|t| t.began);
            list.dedup_by(|a, b| a.turn == b.turn);
            if list.is_empty() { return Err("There is nothing to undo.".to_string()); }
            let mut r = Report::default();
            let mut all: BTreeMap<String, Entry> = BTreeMap::new();
            for t in &mut list {
                if t.busy.is_some() && !t.over { self.settle(t, None, true); self.save(t); }
                r.gone.extend(t.gone.clone());
                r.unknown.extend(t.unknown.clone());
                r.open.extend(t.open.keys().cloned());
                r.commands.extend(t.roots.keys().cloned());
                // What an earlier request moved or made keeps its first place.
                let firsts: Vec<(String, Entry)> = t.files.iter().filter(|(_, e)| e.changed).map(|(name, e)| {
                    let mut e = e.clone();
                    if let Some(o) = e.came.as_ref().and_then(|c| all.get(&key(c))).filter(|o| o.before.is_none()) { (e.came, e.old) = (o.came.clone(), o.old); }
                    (name.clone(), e)
                }).collect();
                for (name, e) in firsts {
                    let Some(first) = all.get_mut(&name) else { all.insert(name, e); continue };
                    // Between two requests the user may have worked on it.
                    if !same(&first.now, &e.before) { first.doubt = Some(Doubt::Others); }
                    first.doubt = first.doubt.or(e.doubt.filter(|d| *d != Doubt::Unsaved));
                    if first.now.is_none() || e.came.is_some() { (first.came, first.old) = (e.came, e.old); }
                    first.now = e.now;
                }
            }
            let id = format!("undo-{}", now());
            let mut mine = Turn { turn: id.clone(), session: list[0].session.clone(), began: now(), over: true, undoes: list.iter().map(|t| t.turn.clone()).collect(), ..Default::default() };
            let mut settled: HashSet<String> = HashSet::new();
            let trouble = |r: &mut Report, path: PathBuf, why: Trouble| match why {
                Trouble::Held(by) => { let by = if by.is_empty() { held::who_has(&path) } else { by }; r.held.push((path, by, false)) }
                Trouble::Unsaved(by) => r.held.push((path, by, true)),
                Trouble::Changed => r.asks.push((path, Doubt::Others)),
                Trouble::Other(why) => r.failed.push((path, why)),
            };
            // First, what was moved goes back to its old place. It may be the only copy there is.
            let moved: Vec<(String, PathBuf)> = all.iter().filter(|(_, e)| e.now.is_some()).filter_map(|(k, e)| Some((k.clone(), e.came.clone()?))).collect();
            for (name, home) in moved {
                let (e, old) = (all[&name].clone(), key(&home));
                let Some(is) = whole(&e.path) else { continue };
                settled.extend([name.clone(), old.clone()]);
                let doubt = if same(&Some(is.clone()), &e.now) { e.doubt } else { Some(Doubt::Others) };
                if let Some(d) = doubt.filter(|_| !anyway) { r.asks.push((e.path, d)); continue; }
                if home.exists() { r.failed.push((e.path, format!("at its old place, {}, there is another file now", home.display()))); continue; }
                let done = let_go(&e.path, &mut || Ok(held::shift(&e.path, &home)?));
                if let Err(why) = done { trouble(&mut r, e.path, why); continue; }
                r.back.push(home.clone());
                let now = whole(&home);
                mine.files.insert(name.clone(), Entry { path: e.path.clone(), before: Some(is), changed: true, named: true, ..Default::default() });
                mine.files.insert(old.clone(), Entry { path: home.clone(), now: now.clone(), came: Some(e.path), changed: true, named: true, ..Default::default() });
                // Another file may have been at the new place before, and this one may have been changed besides.
                if e.before.is_some() { settled.remove(&name); if let Some(e) = all.get_mut(&name) { (e.now, e.doubt) = (None, None); } }
                if let Some(h) = all.get_mut(&old) {
                    if !h.before.as_ref().zip(now.as_ref()).is_some_and(|(a, b)| matches(a, b)) { settled.remove(&old); (h.now, h.doubt) = (now, None); }
                }
            }
            let copied = |b: &State| b.sum.as_ref().map(|s| self.copy(s)).filter(|p| p.is_file());
            // While something is gone of which there is no copy, whatever is new may be just that.
            let missing = all.iter().any(|(k, e)| !settled.contains(k) && look(&e.path).is_none() && match &e.before { Some(b) => copied(b).is_none(), None => e.old });
            for (name, e) in all.into_iter().filter(|(k, _)| !settled.contains(k)) {
                let is = whole(&e.path);
                if same(&is, &e.before) { continue; }
                let copy = match &e.before { None => None, Some(b) => match copied(b) { Some(p) => Some(p), None => { r.lost.push(e.path); continue } } };
                if copy.is_none() && (e.old || missing) { r.stay.push((e.path, if e.old { Stay::Older } else { Stay::Unsure })); continue; }
                let doubt = if same(&is, &e.now) { e.doubt } else { Some(Doubt::Others) };
                if let Some(d) = doubt.filter(|_| !anyway) { r.asks.push((e.path, d)); continue; }
                let written = e.before.as_ref().map_or(0, |b| b.written);
                let mut kept = None;
                let done = let_go(&e.path, &mut || { kept = self.put(&e.path, copy.as_deref(), written, &is)?; Ok(()) });
                if let Err(why) = done { trouble(&mut r, e.path, why); continue; }
                let to = if copy.is_some() { &mut r.back } else { &mut r.removed };
                if !to.contains(&e.path) { to.push(e.path.clone()); }
                let now = whole(&e.path);
                // It was moved back and then given its old content: doing it again moves it, and its content of now goes with it.
                if let Some(from) = mine.files.get(&name).and_then(|m| m.came.clone()) {
                    if let Some(m) = mine.files.get_mut(&key(&from)) { m.before = kept; }
                    if let Some(m) = mine.files.get_mut(&name) { m.now = now; }
                } else if let Some(m) = mine.files.get_mut(&name) { m.now = now; }
                else { mine.files.insert(name, Entry { now, path: e.path, before: kept, changed: true, named: true, ..Default::default() }); }
            }
            // Folders go only if nothing is in them any more.
            let mut made: Vec<_> = list.iter().flat_map(|t| t.made.iter().cloned()).collect();
            made.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
            for p in made { let _ = fs::remove_dir(p); }
            let all_done = r.asks.is_empty() && r.held.is_empty() && r.failed.is_empty();
            // One under way goes on with an empty list, so that what it does from now on can be undone too. What it did stands beside it.
            for t in list.iter_mut().filter(|t| !t.over) {
                if !all_done { t.files.retain(|k, _| !mine.files.contains_key(k)); self.save(t); continue; }
                let empty = Turn { turn: t.turn.clone(), session: t.session.clone(), began: now(), acted: t.acted, ..Default::default() };
                self.save(&empty);
                let whose = mine.undoes.iter_mut().find(|u| **u == t.turn);
                (t.turn, t.over, t.busy) = (format!("{}-{}", t.turn, now()), true, None);
                t.files.retain(|_, e| e.changed);
                t.folders.clear();
                if let Some(u) = whose { *u = t.turn.clone(); }
            }
            if all_done { for t in &mut list {
                t.undone = true;
                for u in &t.undoes { if let Some(mut u) = self.load(u) { u.undone = false; self.save(&u); } }
                self.save(t);
            } }
            if !mine.files.is_empty() { self.save(&mine); r.id = Some(id); }
            Ok(r)
        }).unwrap_or_else(|| Err("The copies are in use. Try again in a moment.".into()))
    }
    /// Writes a copy over a file, or removes the file if there is no copy because it was not there. Gives back how it was,
    /// with a copy of that. Nobody else can have it open meanwhile, and it has to be as it was when it was looked at.
    fn put(&self, path: &Path, copy: Option<&Path>, written: u64, is: &Option<State>) -> Result<Option<State>, Trouble> {
        let bytes = copy.map(fs::read).transpose()?;
        let Some(is) = is else {
            let Some(bytes) = bytes else { return Ok(None) };
            if let Some(folder) = path.parent() { fs::create_dir_all(folder)?; }
            let mut f = OpenOptions::new().write(true).create_new(true).share_mode(0).open(path)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            dated(&f, written);
            return Ok(None);
        };
        // A virus scanner or the search of Windows may look into it for a moment.
        let began = Instant::now();
        let mut f = loop {
            match OpenOptions::new().read(true).write(true).share_mode(0).open(path) {
                Err(e) if e.raw_os_error() == Some(32) && began.elapsed() < Duration::from_millis(600) => std::thread::sleep(Duration::from_millis(50)),
                opened => break opened?,
            }
        };
        if is.sum.is_none() {
            // Too large for a copy. A new one goes to the recycle bin as it is.
            if bytes.is_some() { return Err(Trouble::Other("It has grown too large to keep a copy of how it is now.".into())); }
            if !look(path).is_some_and(|n| n.alike(is)) { return Err(Trouble::Changed); }
            drop(f);
            held::bin(path)?;
            return Ok(Some(is.clone()));
        }
        let mut old = vec![];
        f.read_to_end(&mut old)?;
        let sum = hex(Sha256::digest(&old));
        if is.sum.as_ref() != Some(&sum) { return Err(Trouble::Changed); }
        // Without a copy of what is there now, it is not written over.
        if !self.copy(&sum).is_file() { self.write(&self.copy(&sum), &old)?; }
        match bytes {
            Some(bytes) => {
                f.seek(SeekFrom::Start(0))?;
                f.write_all(&bytes)?;
                f.set_len(bytes.len() as u64)?;
                f.sync_all()?;
                dated(&f, written);
            }
            None => { drop(f); held::bin(path)?; }
        }
        Ok(Some(is.clone()))
    }
}
/// Gives a file back the time it had.
fn dated(f: &File, written: u64) {
    let at = UNIX_EPOCH + Duration::from_micros((written / 10).saturating_sub(11_644_473_600_000_000));
    let _ = f.set_times(fs::FileTimes::new().set_modified(at).set_accessed(SystemTime::now()));
}

/// Whether a button only takes something out of what is open.
fn removes(what: &str) -> bool {
    const WORDS: [&str; 11] = ["delete", "remove", "erase", "discard", "format", "overwrite", "wipe", "löschen", "eliminar", "borrar", "supprimer"];
    let what = what.to_lowercase();
    WORDS.iter().any(|w| what.contains(w))
}

/// Something the model does in a window.
#[derive(Clone, Debug)]
pub struct Deed {
    pub who: Who, pub window: usize, pub program: String, pub title: String, pub since: u64,
    /// Whether text or keys go into it, and what of it cannot be taken back.
    pub wrote: bool, pub gone: Vec<String>,
    /// Files whose whole path is typed, and names without a folder that are typed for saving.
    pub also: Vec<PathBuf>, pub names: Vec<String>,
}
enum Word { Look(usize, String), Before(Deed, mpsc::Sender<()>), After(Deed) }
/// Does the looking and copying for the windows beside the clicks, one after another. A click waits a moment for it at most.
pub struct Keeper { tell: mpsc::Sender<Word> }
/// What was found last: the window with its title, its file, and how the files were for which request.
#[derive(Default)]
struct Found { window: usize, title: String, held: Option<Held>, turn: String, files: HashMap<String, Option<State>> }
impl Keeper {
    pub fn new(store: Store) -> Self {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || {
            let mut found = Found::default();
            for word in told { match word {
                Word::Look(window, program) => { found.find(window, &program); }
                Word::Before(d, done) => { found.before(&store, d); let _ = done.send(()); }
                Word::After(d) => found.after(&store, d),
            } }
        });
        Keeper { tell }
    }
    /// The model looks at this window, so it will soon do something there.
    pub fn look(&self, window: usize, program: String) { let _ = self.tell.send(Word::Look(window, program)); }
    pub fn before(&self, d: Deed) {
        let (done, wait) = mpsc::channel();
        if self.tell.send(Word::Before(d, done)).is_ok() { let _ = wait.recv_timeout(WAITS); }
    }
    pub fn after(&self, d: Deed) { let _ = self.tell.send(Word::After(d)); }
}
impl Found {
    fn find(&mut self, window: usize, program: &str) -> Held {
        let (title, held) = (held::title(window), held::file(window, program, &[]));
        // Excel does not say it while a cell is written in, so what it said before counts then.
        let known = self.held.clone().filter(|h| *h != Held::Unknown && self.window == window && self.title == title);
        let held = if held == Held::Unknown { known.unwrap_or(held) } else { held };
        (self.window, self.title, self.held) = (window, title, Some(held.clone()));
        held
    }
    /// The files that are typed, and those a typed name means if it lies beside the file in the window, as a window for saving opens there.
    fn also(d: &Deed, held: &Held) -> Vec<PathBuf> {
        let beside = held.paths().into_iter().flat_map(|(p, _)| d.names.iter().flat_map(move |n| {
            let (folder, ending) = (p.parent().map(Path::to_path_buf).unwrap_or_default(), p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default());
            [folder.join(n), folder.join(format!("{n}.{ending}"))]
        }).collect::<Vec<_>>());
        d.also.iter().cloned().chain(beside.filter(|p| p.is_file())).collect()
    }
    fn before(&mut self, store: &Store, d: Deed) {
        let known = self.held.clone().filter(|h| *h != Held::Unknown && self.window == d.window && self.title == d.title);
        let held = known.unwrap_or_else(|| self.find(d.window, &d.program));
        self.watch(store, &d, &held);
    }
    fn watch(&mut self, store: &Store, d: &Deed, held: &Held) {
        let also = Self::also(d, held);
        let files: Vec<PathBuf> = held.paths().into_iter().map(|p| p.0).chain(also.iter().cloned()).collect();
        // Nothing is written down again as long as nobody else changed them.
        let same = |f: &PathBuf| self.files.get(&key(f)).is_some_and(|s| match (s, look(f)) { (None, None) => true, (Some(a), Some(b)) => a.untouched(&b), _ => false });
        if files.is_empty() || self.turn == d.who.turn && files.iter().all(same) { return; }
        store.act(&d.who, held, &also, d.since);
        (self.turn, self.files) = (d.who.turn.clone(), files.iter().map(|f| (key(f), look(f))).collect());
    }
    fn after(&mut self, store: &Store, d: Deed) {
        let was = self.held.clone().filter(|_| self.window == d.window).unwrap_or(Held::Nothing);
        let is = self.find(d.window, &d.program);
        self.ended(store, d, was, is);
    }
    fn ended(&mut self, store: &Store, d: Deed, was: Held, is: Held) {
        if was == Held::Nothing && is == Held::Nothing && d.also.is_empty() && d.gone.is_empty() && d.names.is_empty() { return; }
        store.acted(&d, &was, &is, |f| held::shows(d.window, f));
        if self.turn != d.who.turn { (self.turn, self.files) = (d.who.turn.clone(), HashMap::new()); }
        let typed: Vec<String> = self.files.keys().cloned().collect();
        for name in typed { let now = look(Path::new(&name)); self.files.insert(name, now); }
        for (f, _) in is.paths() { self.files.insert(key(&f), look(&f)); }
    }
}
/// The files whose whole path stands in a text. A path in a network is not asked for, as that may take long.
pub fn paths_in(text: &str) -> Vec<PathBuf> {
    // A name may hold a mark that ends a path elsewhere, such as "a (1).txt", so a whole line is tried first.
    let lines = text.lines().map(|l| l.trim().to_string()).filter(|l| l.as_bytes().get(1) == Some(&b':'));
    lines.chain(drives(text)).take(12).map(|p| PathBuf::from(p.trim_end())).filter(|p| p.is_absolute() && p.is_file()).collect::<BTreeSet<_>>().into_iter().collect()
}
/// Whatever begins like the path of a drive in a text, up to a mark that ends it.
fn drives(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(2)).filter(|at| {
        let at = *at;
        bytes[at].is_ascii_alphabetic() && bytes[at + 1] == b':' && matches!(bytes[at + 2], b'\\' | b'/') && (at == 0 || !bytes[at - 1].is_ascii_alphanumeric())
    }).map(|at| { let rest = &text[at..]; rest[..rest.find(['"', '\'', '`', '\n', '\r', ',', ';', ')', '|', '<', '>']).unwrap_or(rest.len())].replace("\\\\", "\\") }).collect()
}

/// Which files a patch of Codex names.
fn patched(patch: &str, cwd: &Path) -> Vec<PathBuf> {
    const HEADS: [&str; 4] = ["*** Update File: ", "*** Add File: ", "*** Delete File: ", "*** Move to: "];
    patch.lines().filter_map(|l| HEADS.iter().find_map(|h| l.trim_start().strip_prefix(h))).filter_map(|p| std::path::absolute(cwd.join(p.trim())).ok()).collect()
}
/// Commands that only look.
const LOOKS: [&str; 20] = ["get-content", "gc", "cat", "type", "head", "tail", "get-childitem", "gci", "ls", "dir", "rg", "grep", "findstr", "select-string", "select-object", "measure-object", "format-table", "get-location", "pwd", "echo"];
fn only_looks(command: &str) -> bool {
    let programs = crate::guard::programs(command);
    !command.contains('>') && !programs.is_empty() && programs.iter().all(|w| {
        let first = w[0].to_lowercase();
        LOOKS.contains(&first.as_str()) || first == "git" && w.get(1).is_some_and(|s| ["status", "diff", "log", "show"].contains(&s.as_str()))
    })
}
/// Puts the folder in the place of its short name, such as ~ or $env:TEMP.
fn spelled(word: &str) -> String {
    let home = || std::env::var("USERPROFILE").unwrap_or_default();
    for short in ["~", "$home", "$env:userprofile", "%userprofile%"] {
        if let Some(rest) = word.get(short.len()..).filter(|r| word[..short.len()].eq_ignore_ascii_case(short) && (r.is_empty() || r.starts_with(['\\', '/']))) { return home() + rest; }
    }
    let var = word.strip_prefix("$env:").or_else(|| word.strip_prefix("$Env:")).and_then(|r| r.split_once(['\\', '/'])).or_else(|| word.strip_prefix('%').and_then(|r| r.split_once('%')));
    match var.and_then(|(name, rest)| Some((std::env::var(name).ok()?, rest))) { Some((folder, rest)) => format!("{folder}\\{}", rest.trim_start_matches(['\\', '/'])), None => word.into() }
}
/// The files a command names, whether they are there or not, and the folders.
fn meant(command: &str, cwd: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut files, mut folders, mut here) = (BTreeSet::new(), BTreeSet::from([cwd.to_path_buf()]), cwd.to_path_buf());
    let mut take = |word: &str, here: &Path| {
        let mut word = spelled(word.trim());
        // Of C:\\a\\*.pdf the folder is meant, with whatever is in it.
        if let Some(at) = word.find(['*', '?']) { word = match word[..at].rfind(['\\', '/']) { Some(end) => word[..=end].into(), None => ".".into() }; }
        if word.is_empty() || word.starts_with('-') || word.contains(['"', '<', '>', '|', '\n', '$']) || word.contains("://") { return; }
        let Ok(path) = std::path::absolute(here.join(&word)) else { return };
        if path.is_dir() { folders.insert(path); }
        // A program that is started is no file it works on.
        else if path.extension().is_some_and(|e| ["exe", "dll", "com"].iter().any(|p| e.eq_ignore_ascii_case(p))) {}
        else if path.is_file() || path.extension().is_some() && path.ancestors().skip(1).take(3).any(Path::is_dir) { files.insert(path); }
    };
    for words in crate::guard::programs(command) {
        if ["cd", "set-location", "pushd", "sl"].contains(&words[0].to_lowercase().as_str()) {
            if let Some(to) = words.iter().skip(1).find(|w| !w.starts_with('-')) { here.push(spelled(to)); take(".", &here); }
            continue;
        }
        for word in words.iter().flat_map(|w| w.split('>')) { take(word, &here); }
    }
    // In code on the line itself, such as open('C:\\a b\\c.txt'), a path is only a part of a word.
    for path in drives(command) { take(&path, &here); }
    (files.into_iter().collect(), folders.into_iter().collect())
}

/// Called by the check before every command and every patch, with what Codex tells it. It never stands in their way.
pub fn before_tool(ask: &Value) {
    if ask["review_only"] == true || ask["tool_target_is_remote"] == true { return; }
    // A new Codex is tried in a folder and a home of its own.
    if std::env::var("CODEX_HOME").is_ok_and(|h| h.ends_with("codex-trial")) { return; }
    let (Some(w), Some(command), Some(cwd), Some(store)) = (Who::new(ask["session_id"].as_str(), ask["turn_id"].as_str()), ask["tool_input"]["command"].as_str(), ask["cwd"].as_str().map(Path::new), Store::own()) else { return };
    if ask["tool_name"] == "apply_patch" { return store.before(&w, &patched(command, cwd), &[], false); }
    if only_looks(command) { return; }
    let (files, folders) = meant(command, cwd);
    store.before(&w, &files, &folders, true);
}
/// Hears from Codex when a command, a patch or a request is done. Looking takes a moment, so it is done aside.
pub fn note(line: &str, events: &Channel<String>) {
    let over = line.contains("\"turn/completed\"");
    if !over && !(line.contains("\"item/completed\"") && (line.contains("\"commandExecution\"") || line.contains("\"fileChange\""))) { return; }
    let Ok(told) = serde_json::from_str::<Value>(line) else { return };
    let (p, method) = (&told["params"], told["method"].as_str().unwrap_or_default());
    let turn = match method {
        "turn/completed" => p["turn"]["id"].as_str(),
        "item/completed" if ["commandExecution", "fileChange"].contains(&p["item"]["type"].as_str().unwrap_or_default()) => p["turnId"].as_str(),
        _ => None,
    };
    let (Some(turn), Some(store)) = (turn.map(String::from), Store::own()) else { return };
    let events = events.clone();
    std::thread::spawn(move || {
        if !over { return store.after(&turn); }
        store.over(&turn);
        let _ = events.send(json!({ "method": "tephra/kept", "params": {} }).to_string());
    });
}

fn store() -> Result<Store, String> { Store::own().ok_or_else(|| "Windows does not say where the copies are.".into()) }
#[tauri::command(async)]
pub fn undo_list() -> Result<Value, String> { Ok(store()?.told()) }
#[tauri::command(async)]
pub fn undo_forget(turn: Option<String>) -> Result<(), String> { store()?.forget(turn.as_deref()); Ok(()) }
#[tauri::command(async)]
pub fn undo_switch(on: bool) -> Result<(), String> {
    let store = store()?;
    if !on { return fs::create_dir_all(&store.root).and_then(|_| fs::write(store.switch(), "")).map_err(|e| e.to_string()); }
    if store.off() { fs::remove_file(store.switch()).map_err(|e| e.to_string())?; }
    Ok(())
}
#[tauri::command(async)]
pub fn undo_run(turns: Vec<String>, anyway: bool) -> Result<Report, String> {
    let store = store()?;
    // Word and Excel are asked from a thread of its own. One that does not answer must not hold up the window.
    held::asking(Duration::from_secs(17), move || store.undo(&turns, anyway, &held::let_go)).unwrap_or_else(|| Err("A program that has the file open does not answer. Look at it, then try again.".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for every test, with the copies beside the work.
    struct Place { folder: PathBuf, store: Store }
    impl Place {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("tephra-keep-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("work")).unwrap();
            Place { store: Store::new(folder.join("undo")), folder }
        }
        fn at(&self, name: &str) -> PathBuf { self.folder.join("work").join(name) }
        fn put(&self, name: &str, words: &str) { fs::write(self.at(name), words).unwrap(); }
        fn has(&self, name: &str) -> String { fs::read_to_string(self.at(name)).unwrap_or_else(|_| "(none)".into()) }
        /// A command that names these files.
        fn command(&self, turn: &str, names: &[&str], f: impl FnOnce()) { self.store.before(&who(turn), &names.iter().map(|n| self.at(n)).collect::<Vec<_>>(), &[self.folder.join("work")], true); f(); self.store.after(turn); }
        /// A file that is a year old.
        fn aged(&self, name: &str, words: &str) { self.put(name, words); dated(&File::options().write(true).open(self.at(name)).unwrap(), now() - 365 * 24 * 3600 * SECOND); }
        fn act(&self, turn: &str, held: &Held, also: &[PathBuf]) -> u64 { std::thread::sleep(Duration::from_millis(20)); let since = now(); self.store.act(&who(turn), held, also, since); since }
        fn acted(&self, turn: &str, title: &str, was: &Held, is: &Held, since: u64, gone: &[&str], shows: impl Fn(&Path) -> Option<bool>) { self.store.acted(&deed(turn, title, since, gone), was, is, shows); }
        fn undo(&self, turns: &[&str], anyway: bool) -> Report { self.store.undo(&turns.iter().map(|t| t.to_string()).collect::<Vec<_>>(), anyway, &|_, put| put()).unwrap() }
    }
    impl Drop for Place { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.folder); } }
    fn deed(turn: &str, title: &str, since: u64, gone: &[&str]) -> Deed { Deed { who: who(turn), window: 0, program: String::new(), title: title.into(), since, wrote: gone.is_empty(), gone: gone.iter().map(|g| g.to_string()).collect(), also: vec![], names: vec![] } }
    fn who(turn: &str) -> Who { Who { session: "s".into(), turn: turn.into() } }

    #[test]
    fn what_a_command_did_is_undone_and_done_again() {
        let p = Place::new("command");
        p.put("a.txt", "old\r\n");
        p.put("b.txt", "stays");
        p.put("c.txt", "goes");
        let was = look(&p.at("a.txt")).unwrap().written;
        p.command("t1", &["a.txt", "c.txt"], || {
            p.put("a.txt", "new");
            fs::remove_file(p.at("c.txt")).unwrap();
            fs::create_dir(p.at("sub")).unwrap();
        });
        p.store.over("t1");
        let r = p.undo(&["t1"], false);
        assert_eq!((p.has("a.txt").as_str(), p.has("b.txt").as_str(), p.has("c.txt").as_str()), ("old\r\n", "stays", "goes"));
        assert!(!p.at("sub").exists() && r.back.len() == 2 && r.asks.is_empty());
        assert_eq!(look(&p.at("a.txt")).unwrap().written / 10, was / 10, "it has its time back");
        assert!(p.store.undo(&["t1".into()], false, &|_, put| put()).is_err(), "it is undone only once");
        let again = p.undo(&[r.id.as_deref().unwrap()], false);
        assert_eq!((p.has("a.txt").as_str(), p.has("c.txt").as_str(), again.back.len(), again.removed.len()), ("new", "(none)", 1, 1));
        p.undo(&["t1"], false);
        assert_eq!((p.has("a.txt").as_str(), p.has("c.txt").as_str()), ("old\r\n", "goes"));
    }
    #[test]
    fn what_the_user_changed_since_is_asked_about() {
        let p = Place::new("since");
        p.put("a.txt", "old");
        p.command("t1", &["a.txt"], || p.put("a.txt", "model"));
        p.store.over("t1");
        p.put("a.txt", "user");
        let r = p.undo(&["t1"], false);
        assert_eq!((p.has("a.txt").as_str(), &r.asks), ("user", &vec![(p.at("a.txt"), Doubt::Others)]));
        assert!(r.id.is_none());
        let r = p.undo(&["t1"], true);
        assert_eq!(p.has("a.txt"), "old");
        // Even then the user's version is not lost.
        p.undo(&[r.id.as_deref().unwrap()], false);
        assert_eq!(p.has("a.txt"), "user");
    }
    #[test]
    fn a_job_of_several_requests_is_undone_as_one() {
        let p = Place::new("job");
        p.put("a.txt", "0");
        p.command("t1", &["a.txt"], || p.put("a.txt", "1"));
        p.command("t1", &["a.txt"], || p.put("a.txt", "2"));
        p.store.over("t1");
        p.command("t2", &["a.txt"], || p.put("a.txt", "3"));
        p.store.over("t2");
        assert!(p.undo(&["t2", "t1"], false).asks.is_empty());
        assert_eq!(p.has("a.txt"), "0");
        // The user's work between two requests is not lost without a question.
        p.command("t3", &["a.txt"], || p.put("a.txt", "4"));
        p.store.over("t3");
        p.put("a.txt", "user");
        p.command("t4", &["a.txt"], || p.put("a.txt", "5"));
        p.store.over("t4");
        assert_eq!(p.undo(&["t3", "t4"], false).asks.len(), 1);
        assert_eq!(p.has("a.txt"), "5");
        assert!(p.undo(&["t4"], false).asks.is_empty());
        assert_eq!(p.has("a.txt"), "user");
    }
    #[test]
    fn the_users_own_change_before_the_model_is_what_comes_back() {
        let p = Place::new("own");
        p.put("a.txt", "old");
        p.command("t1", &["a.txt"], || {});
        p.put("a.txt", "user");
        p.command("t1", &["a.txt"], || p.put("a.txt", "model"));
        p.store.over("t1");
        assert!(p.undo(&["t1"], false).asks.is_empty());
        assert_eq!(p.has("a.txt"), "user");
    }
    #[test]
    fn a_program_that_has_it_open_is_told_first() {
        let p = Place::new("open");
        p.put("a.txt", "old");
        p.command("t1", &["a.txt"], || p.put("a.txt", "new"));
        p.store.over("t1");
        let hold = OpenOptions::new().read(true).share_mode(1).open(p.at("a.txt")).unwrap();
        let r = p.undo(&["t1"], false);
        assert_eq!((r.held.len(), p.has("a.txt").as_str()), (1, "new"));
        drop(hold);
        assert_eq!((p.undo(&["t1"], false).held.len(), p.has("a.txt").as_str()), (0, "old"));
    }
    #[test]
    fn a_window_shows_which_of_two_files_it_was() {
        let p = Place::new("window");
        fs::create_dir(p.at("x")).unwrap();
        p.put("n.txt", "one");
        p.put("x/n.txt", "two");
        let held = Held::Perhaps { paths: vec![p.at("n.txt"), p.at("x/n.txt")], unsaved: false };
        let since = p.act("t1", &held, &[]);
        p.put("x/n.txt", "two and more");
        p.acted("t1", "n.txt - Notepad", &held, &held, since, &[], |f| Some(fs::read_to_string(f).unwrap() == "two and more"));
        p.store.over("t1");
        let r = p.undo(&["t1"], false);
        assert_eq!((r.back, p.has("n.txt").as_str(), p.has("x/n.txt").as_str()), (vec![p.at("x/n.txt")], "one", "two"));
        // If the window does not tell its text, the user is asked.
        let since = p.act("t2", &held, &[]);
        p.put("n.txt", "changed");
        p.acted("t2", "n.txt - Notepad", &held, &held, since, &[], |_| None);
        p.store.over("t2");
        assert_eq!(p.undo(&["t2"], false).asks, vec![(p.at("n.txt"), Doubt::Name)]);
    }
    #[test]
    fn what_cannot_be_undone_is_told() {
        let p = Place::new("told");
        p.put("a.docx", "old");
        let held = Held::File { path: p.at("a.docx"), unsaved: false };
        p.act("t1", &held, &[]);
        // Written but not saved, then something sent.
        p.acted("t1", "a - Word", &held, &held, now(), &[], |_| None);
        p.acted("t1", "Inbox", &Held::Nothing, &Held::Nothing, now(), &["Send"], |_| None);
        p.store.over("t1");
        let r = p.undo(&["t1"], false);
        assert_eq!((r.open, r.gone.len(), r.back.len()), (vec!["a - Word".to_string()], 1, 0));
        // Saved over a file nobody had looked at.
        p.put("b.docx", "theirs");
        std::thread::sleep(Duration::from_millis(30));
        let since = p.act("t2", &held, &[]);
        std::thread::sleep(Duration::from_millis(30));
        p.put("b.docx", "model");
        p.acted("t2", "b - Word", &held, &Held::File { path: p.at("b.docx"), unsaved: false }, since, &[], |_| None);
        p.store.over("t2");
        assert_eq!(p.undo(&["t2"], false).lost, vec![p.at("b.docx")]);
        assert_eq!(p.has("b.docx"), "model");
    }
    #[test]
    fn work_that_was_cut_off_is_asked_about() {
        let p = Place::new("cut");
        p.put("a.txt", "old");
        p.store.before(&who("t1"), &[], &[p.folder.join("work")], true);
        p.put("a.txt", "somebody");
        p.store.mend();
        assert_eq!(p.undo(&["t1"], false).asks, vec![(p.at("a.txt"), Doubt::Others)]);
    }
    #[test]
    fn a_file_that_was_moved_goes_back_and_is_never_binned() {
        let p = Place::new("moved");
        for n in ["a.pdf", "b.pdf"] { p.aged(n, n); }
        // As if it were too large for a copy: only its size and time are known.
        p.store.before(&who("t1"), &[p.at("a.pdf"), p.at("b.pdf")], &[p.folder.join("work")], true);
        let mut t = p.store.load("t1").unwrap();
        for e in t.files.values_mut() { for s in [&mut e.before, &mut e.now] { s.as_mut().unwrap().sum = None; } }
        p.store.save(&t);
        fs::create_dir(p.at("pdf")).unwrap();
        fs::rename(p.at("a.pdf"), p.at("pdf/a.pdf")).unwrap();
        fs::rename(p.at("b.pdf"), p.at("pdf/other name.pdf")).unwrap();
        p.store.after("t1");
        p.store.over("t1");
        assert_eq!(p.store.told()["turns"][0]["files"].as_array().unwrap().iter().filter(|f| f["kind"] == "moved").count(), 2);
        let r = p.undo(&["t1"], false);
        assert_eq!((p.has("a.pdf").as_str(), p.has("b.pdf").as_str(), r.removed.len(), r.lost.len(), r.back.len()), ("a.pdf", "b.pdf", 0, 0, 2));
        assert!(!p.at("pdf").exists());
        // And once more.
        let r = p.undo(&[r.id.as_deref().unwrap()], false);
        assert_eq!((p.has("pdf/a.pdf").as_str(), p.has("a.pdf").as_str(), r.removed.len()), ("a.pdf", "(none)", 0));
    }
    #[test]
    fn what_was_moved_in_two_steps_and_changed_goes_back_too() {
        let p = Place::new("steps");
        p.aged("a.txt", "old");
        p.command("t1", &["a.txt"], || { fs::create_dir(p.at("x")).unwrap(); fs::rename(p.at("a.txt"), p.at("x/a.txt")).unwrap(); });
        p.store.over("t1");
        p.command("t2", &["x/a.txt"], || fs::rename(p.at("x/a.txt"), p.at("c.txt")).unwrap());
        p.command("t2", &["c.txt"], || p.put("c.txt", "new"));
        p.store.over("t2");
        let r = p.undo(&["t1", "t2"], false);
        assert_eq!((p.has("a.txt").as_str(), p.has("c.txt").as_str(), r.removed.len(), r.asks.len()), ("old", "(none)", 0, 0));
        p.undo(&[r.id.as_deref().unwrap()], false);
        assert_eq!((p.has("a.txt").as_str(), p.has("c.txt").as_str()), ("(none)", "new"));
    }
    #[test]
    fn what_was_there_before_or_may_be_the_only_copy_stays() {
        let p = Place::new("stays");
        // From a folder that nobody watched.
        fs::create_dir(p.folder.join("far")).unwrap();
        p.aged("tmp.pdf", "theirs");
        fs::rename(p.at("tmp.pdf"), p.folder.join("far/x.pdf")).unwrap();
        p.command("t1", &["x.pdf"], || fs::rename(p.folder.join("far/x.pdf"), p.at("x.pdf")).unwrap());
        p.store.over("t1");
        let r = p.undo(&["t1"], true);
        assert_eq!((r.stay, r.removed.len(), p.has("x.pdf").as_str()), (vec![(p.at("x.pdf"), Stay::Older)], 0, "theirs"));
        // One without a copy is gone, and something new is there that cannot be matched.
        p.put("big.bin", "big");
        p.store.before(&who("t2"), &[p.at("big.bin"), p.at("new.bin")], &[p.folder.join("work")], true);
        let mut t = p.store.load("t2").unwrap();
        let e = t.files.get_mut(&key(&p.at("big.bin"))).unwrap();
        for s in [&mut e.before, &mut e.now] { s.as_mut().unwrap().sum = None; }
        p.store.save(&t);
        fs::remove_file(p.at("big.bin")).unwrap();
        p.put("new.bin", "packed");
        p.store.after("t2");
        p.store.over("t2");
        let r = p.undo(&["t2"], true);
        assert_eq!((r.stay, r.lost, p.has("new.bin").as_str()), (vec![(p.at("new.bin"), Stay::Unsure)], vec![p.at("big.bin")], "packed"));
    }
    #[test]
    fn a_copy_of_a_file_that_is_still_there_goes_again() {
        let p = Place::new("twin");
        p.aged("a.txt", "old");
        p.command("t1", &["a.txt", "b.txt"], || { fs::copy(p.at("a.txt"), p.at("b.txt")).unwrap(); });
        p.store.over("t1");
        let r = p.undo(&["t1"], false);
        assert_eq!((r.removed, p.has("a.txt").as_str()), (vec![p.at("b.txt")], "old"));
    }
    #[test]
    fn after_a_break_new_files_are_the_users() {
        let p = Place::new("added");
        p.put("a.txt", "old");
        p.store.before(&who("t1"), &[p.at("a.txt")], &[p.folder.join("work")], true);
        p.put("a.txt", "somebody");
        p.put("thesis.docx", "theirs");
        p.store.mend();
        assert_eq!(p.store.told()["turns"][0]["files"].as_array().unwrap().len(), 1);
        p.undo(&["t1"], true);
        assert_eq!((p.has("a.txt").as_str(), p.has("thesis.docx").as_str()), ("old", "theirs"));
    }
    #[test]
    fn what_a_short_command_does_not_name_is_asked_about() {
        let p = Place::new("short");
        for n in ["a.txt", "mine.txt"] { p.put(n, "old"); }
        p.command("t1", &["a.txt"], || for n in ["a.txt", "mine.txt", "added.txt"] { p.put(n, "new"); });
        p.store.over("t1");
        let r = p.undo(&["t1"], false);
        assert_eq!(r.asks, vec![(p.at("added.txt"), Doubt::Meanwhile), (p.at("mine.txt"), Doubt::Meanwhile)]);
        assert_eq!((p.has("a.txt").as_str(), p.has("mine.txt").as_str(), p.has("added.txt").as_str()), ("old", "new", "new"));
        // A file one command named is not named by the next.
        p.put("a.txt", "old");
        p.command("t2", &["a.txt"], || {});
        p.command("t2", &[], || p.put("a.txt", "saved by the user"));
        p.store.over("t2");
        assert_eq!(p.undo(&["t2"], false).asks.len(), 1);
    }
    #[test]
    fn a_request_under_way_can_be_undone_again() {
        let p = Place::new("running");
        p.put("a.txt", "old");
        p.command("t1", &["a.txt"], || p.put("a.txt", "first"));
        let first = p.undo(&["t1"], false);
        assert_eq!(p.has("a.txt"), "old");
        p.command("t1", &["a.txt"], || p.put("a.txt", "second"));
        p.store.over("t1");
        assert!(p.undo(&["t1"], false).asks.is_empty());
        assert_eq!(p.has("a.txt"), "old");
        p.undo(&[first.id.as_deref().unwrap()], false);
        assert_eq!(p.has("a.txt"), "first");
    }
    #[test]
    fn a_file_whose_path_is_typed_for_saving_has_a_copy() {
        let p = Place::new("typed");
        for n in ["doc.docx", "other.docx", "beside.docx"] { p.put(n, n); }
        let doc = Held::File { path: p.at("doc.docx"), unsaved: false };
        let mut found = Found { window: 1, title: "doc - Word".into(), held: Some(doc.clone()), ..Default::default() };
        std::thread::sleep(Duration::from_millis(20));
        let mut d = Deed { window: 1, also: vec![p.at("other.docx")], names: vec!["beside".into()], ..deed("t1", "doc - Word", now(), &[]) };
        found.before(&p.store, d.clone());
        std::thread::sleep(Duration::from_millis(20));
        // Typed in one step, saved with the next.
        found.ended(&p.store, d.clone(), doc.clone(), doc.clone());
        (d.since, d.also, d.names) = (now(), vec![], vec![]);
        found.before(&p.store, d.clone());
        for n in ["other.docx", "beside.docx"] { p.put(n, "model"); }
        found.ended(&p.store, d, doc, Held::File { path: p.at("other.docx"), unsaved: false });
        p.store.over("t1");
        let r = p.undo(&["t1"], false);
        assert_eq!((p.has("other.docx").as_str(), p.has("beside.docx").as_str(), r.lost.len(), r.unknown.len()), ("other.docx", "beside.docx", 0, 0));
        // A name whose folder is not known, and that is not seen afterwards.
        let d = Deed { names: vec!["report.docx".into()], ..deed("t2", "New - Word", now(), &[]) };
        found.ended(&p.store, d, Held::Nothing, Held::Nothing);
        p.store.over("t2");
        assert!(p.undo(&["t2"], false).unknown.contains("report.docx"));
    }
    #[test]
    fn a_copy_that_comes_too_late_is_not_taken_for_the_old_file() {
        let p = Place::new("late");
        p.put("a.docx", "old");
        std::thread::sleep(Duration::from_millis(30));
        let (since, held) = (now(), Held::File { path: p.at("a.docx"), unsaved: false });
        std::thread::sleep(Duration::from_millis(30));
        p.put("a.docx", "model");
        p.store.act(&who("t1"), &held, &[], since);
        p.acted("t1", "a - Word", &held, &held, since, &[], |_| None);
        p.store.over("t1");
        let r = p.undo(&["t1"], true);
        assert_eq!((r.lost, r.back.len(), p.has("a.docx").as_str()), (vec![p.at("a.docx")], 0, "model"));
    }
    #[test]
    fn what_was_sent_from_a_file_stays_listed() {
        let p = Place::new("sent");
        p.put("a.docx", "x");
        let held = Held::File { path: p.at("a.docx"), unsaved: false };
        p.acted("t1", "a - Word", &held, &held, now(), &["Send button", "Delete button"], |_| None);
        p.store.over("t1");
        assert_eq!(p.undo(&["t1"], false).gone.into_iter().collect::<Vec<_>>(), ["Send button in a - Word"]);
    }
    #[test]
    fn copies_go_when_the_user_says_so_or_none_are_wanted() {
        let p = Place::new("forget");
        p.put("a.txt", "old");
        p.command("t1", &["a.txt"], || p.put("a.txt", "new"));
        p.store.over("t1");
        assert_eq!(p.store.told()["turns"][0]["files"][0]["kind"], "changed");
        p.store.forget(None);
        assert_eq!((p.store.told()["turns"].as_array().unwrap().len(), p.store.told()["size"].as_u64()), (0, Some(0)));
        fs::write(p.store.switch(), "").unwrap();
        p.command("t2", &["a.txt"], || p.put("a.txt", "newer"));
        assert!(p.store.told()["turns"].as_array().unwrap().is_empty());
    }
    #[test]
    fn a_command_says_which_files_it_means() {
        let p = Place::new("meant");
        p.put("a b.txt", "x");
        let work = p.folder.join("work");
        let other = p.folder.join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("c.txt"), "x").unwrap();
        let files = |c: &str| meant(c, &work).0;
        assert_eq!(files("Set-Content 'a b.txt' hi"), vec![p.at("a b.txt")]);
        assert_eq!(files("echo hi>new.txt"), vec![p.at("new.txt")]);
        assert_eq!(files("mkdir made; echo hi > made/new.txt"), vec![p.at("made/new.txt")]);
        p.put("c (1).txt", "x");
        assert_eq!(paths_in(&p.at("c (1).txt").to_string_lossy()), vec![p.at("c (1).txt")]);
        let c = other.join("c.txt");
        assert_eq!(files(&format!("python -c \"open('{}','w')\"", c.to_string_lossy().replace('\\', "\\\\"))), vec![c.clone()]);
        assert_eq!(files("cd ..\\other; Remove-Item c.txt"), vec![c]);
        assert!(meant("cd ..\\other; npm run build", &work).1.contains(&other));
        assert!(meant(&format!("Move-Item {}\\*.pdf .", other.display()), &work).1.contains(&other), "the folder of a wildcard is watched");
        assert!(meant("Move-Item '..\\other\\*.pdf' .", &work).1.contains(&other));
        assert!(only_looks("Get-Content a.txt | Select-Object -First 3") && only_looks("git diff") && !only_looks("cat a > b") && !only_looks("git checkout ."));
        assert_eq!(patched("*** Begin Patch\n*** Update File: a.txt\n@@\n-x\n+y\n*** Move to: d.txt\n*** End Patch", &work), vec![p.at("a.txt"), p.at("d.txt")]);
        assert!(Who::of(&json!({ "_meta": { "x-codex-turn-metadata": { "session_id": "a", "turn_id": "../b" } } })).is_none());
    }
    /// What the window does with the copies, for a check from outside (undo-checks/undo.py): `KEEP_DO` is after, over, undo or
    /// anyway, and `KEEP_TURNS` the requests. LOCALAPPDATA has to be a folder of the check.
    #[test]
    #[ignore]
    fn by_hand() {
        let (what, turns) = (std::env::var("KEEP_DO").expect("KEEP_DO"), std::env::var("KEEP_TURNS").expect("KEEP_TURNS"));
        let turns: Vec<String> = turns.split(',').map(String::from).collect();
        assert!(std::env::var("LOCALAPPDATA").is_ok_and(|l| l.contains("undo-check")), "never with the user's own copies");
        match what.as_str() {
            "after" => turns.iter().for_each(|t| store().unwrap().after(t)),
            "over" => turns.iter().for_each(|t| store().unwrap().over(t)),
            _ => println!("REPORT {}", serde_json::to_string(&undo_run(turns, what == "anyway")).unwrap()),
        }
    }
}
