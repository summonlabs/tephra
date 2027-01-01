//! Files the user puts into a message. A web page gets no path for a file that is dropped on it, only what is in it, so the
//! window hands that over in pieces, and no file is ever whole in memory. The copy waits in a place of Tephra's own. When the
//! message goes out, it is copied into `attachments` in the folder of the chat. The user's own file is only ever read.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Manager};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

/// What stays free on a drive, so that Windows and everything else go on working.
const SPARE: u64 = 500 << 20;

/// A file or folder of a message. Without a path it still waits, under its number.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Attached {
    #[serde(default)]
    id: String,
    name: String,
    /// Its size in words, as the window shows it.
    #[serde(default)]
    about: String,
    #[serde(default)]
    path: Option<String>,
}

/// The files being written now, and how much of each is there.
static OPEN: LazyLock<Mutex<HashMap<String, (File, u64)>>> = LazyLock::new(Mutex::default);
fn open() -> MutexGuard<'static, HashMap<String, (File, u64)>> { OPEN.lock().unwrap_or_else(|e| e.into_inner()) }

fn waiting(app: &AppHandle) -> Result<PathBuf, String> { Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("attached")) }

/// What was never sent is of no use after a start.
pub fn clear(app: &AppHandle) {
    if let Ok(dir) = waiting(app) { std::thread::spawn(move || fs::remove_dir_all(dir)); }
}

/// The place of one file that waits. Its number comes from a page, so it may be nothing but a number.
fn place_of(base: &Path, id: &str) -> Result<PathBuf, String> {
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("That file is not known.".into()); }
    Ok(base.join(id))
}

/// A name Windows takes. A phone allows more signs than Windows does.
fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    let (stem, end) = halves(name);
    let end: String = end.chars().take(20).collect();
    let stem: String = stem.chars().take(120 - end.chars().count()).collect();
    let first = stem.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let taken = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")) && first.as_bytes()[3].is_ascii_digit());
    if stem.is_empty() && end.is_empty() { return "file".into(); }
    format!("{}{stem}{end}", if taken { "_" } else { "" }).trim_end_matches(['.', ' ']).to_string()
}
/// The name and its ending, dot included.
fn halves(name: &str) -> (&str, &str) { name.rfind('.').filter(|at| *at > 0).map_or((name, ""), |at| name.split_at(at)) }

/// The same name with a number, for when it is taken.
fn numbered(name: &str, n: u32, folder: bool) -> String {
    let (stem, end) = if folder { (name, "") } else { halves(name) };
    if n < 2 { name.into() } else { format!("{stem} ({n}){end}") }
}

fn why(e: &io::Error) -> String {
    match (e.raw_os_error(), e.kind()) {
        (Some(39 | 112), _) => "the drive is full".into(),
        (_, ErrorKind::PermissionDenied) => "Windows does not allow it".into(),
        _ => e.to_string(),
    }
}

/// The bytes still free where a folder is. Not knowing is no reason to stop anybody.
fn free(dir: &Path) -> u64 {
    let (wide, mut left): (Vec<u16>, u64) = (dir.to_string_lossy().encode_utf16().chain([0]).collect(), 0);
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut left, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 { u64::MAX } else { left }
}

/// Makes room for a file or a folder that is about to come, and returns its number and the name it has here.
fn begin(base: &Path, name: &str, size: u64, folder: bool) -> Result<Attached, String> {
    let name = clean(name);
    fs::create_dir_all(base).map_err(|e| format!("{name} could not be attached: {}.", why(&e)))?;
    if free(base) < size.saturating_add(SPARE) { return Err(format!("There is not enough room on the drive of Windows for {name}.")); }
    let id = format!("{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
    let dir = place_of(base, &id)?;
    let made = fs::create_dir(&dir).and_then(|_| if folder { fs::create_dir(dir.join(&name)) } else { write_to(&id, &dir.join(&name)) });
    made.map_err(|e| format!("{name} could not be attached: {}.", why(&e)))?;
    Ok(Attached { id, name, about: String::new(), path: None })
}
fn write_to(id: &str, path: &Path) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    open().insert(id.into(), (file, 0));
    Ok(())
}

/// The next file of a folder. Nothing in its path can lead out of that folder.
fn next(base: &Path, id: &str, name: &str, path: &str) -> Result<(), String> {
    let mut to = place_of(base, id)?.join(clean(name));
    if !to.is_dir() { return Err("That file is not known.".into()); }
    for part in path.split(['/', '\\']).filter(|p| !p.trim_matches(['.', ' ']).is_empty()) { to.push(clean(part)); }
    to.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| write_to(id, &to)).map_err(|e| format!("{path} could not be attached: {}.", why(&e)))
}

/// One more piece of the file that is open. It has to follow the last one, so none is missing or there twice.
fn piece(id: &str, at: u64, bytes: &[u8]) -> Result<(), String> {
    let mut all = open();
    let (file, have) = all.get_mut(id).ok_or("That file is not known.")?;
    if *have != at { return Err("A piece of the file is missing. Add it again.".into()); }
    file.write_all(bytes).map_err(|e| format!("The file could not be copied: {}.", why(&e)))?;
    *have += bytes.len() as u64;
    Ok(())
}

fn forget(base: &Path, id: &str) {
    open().remove(id);
    if let Ok(dir) = place_of(base, id) { let _ = fs::remove_dir_all(dir); }
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    for e in fs::read_dir(from)? {
        let (e, to) = { let e = e?; let to = to.join(e.file_name()); (e, to) };
        if e.file_type()?.is_dir() { fs::create_dir(&to)?; copy_folder(&e.path(), &to)?; } else { fs::copy(e.path(), &to)?; }
    }
    Ok(())
}

/// Puts what waits into the folder of the chat: everything, or nothing if one cannot be.
fn place(base: &Path, folder: &Path, files: Vec<Attached>) -> Result<Vec<Attached>, String> {
    if files.is_empty() { return Ok(files); }
    if !folder.is_dir() { return Err("The folder of this chat is missing, so nothing was sent.".into()); }
    let to = folder.join("attachments");
    let ids: Vec<String> = files.iter().filter(|f| f.path.is_none()).map(|f| f.id.clone()).collect();
    let mut made = Vec::new();
    let done: Result<Vec<Attached>, String> = files.into_iter().map(|f| put(base, &to, f, &mut made)).collect();
    if done.is_ok() {
        for id in ids { forget(base, &id); }
    } else {
        for path in made { let _ = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }; }
        let _ = fs::remove_dir(&to); // only if nothing else is in it
    }
    done
}

fn put(base: &Path, to: &Path, mut f: Attached, made: &mut Vec<PathBuf>) -> Result<Attached, String> {
    // From a message that was sent before: it is there already, perhaps under another name of the folder.
    if let Some(path) = f.path.as_deref().map(Path::new) {
        let now = [path.to_path_buf(), to.join(path.file_name().unwrap_or_default())].into_iter().find(|p| p.exists());
        let now = now.ok_or(format!("Nothing was sent, as {} is not there any more. Take it out of the message, or add it again.", f.name))?;
        f.path = Some(now.to_string_lossy().into_owned());
        return Ok(f);
    }
    let from = place_of(base, &f.id)?.join(clean(&f.name));
    open().remove(&f.id);
    let Ok(folder) = fs::metadata(&from).map(|m| m.is_dir()) else { return Err(format!("Nothing was sent, as {} has to be added again.", f.name)) };
    let fail = |e: io::Error| format!("Nothing was sent, as {} could not be copied into the folder of this chat: {}.", f.name, why(&e));
    fs::create_dir_all(to).map_err(fail)?;
    let mut n = 1;
    let path = loop {
        let path = to.join(numbered(&clean(&f.name), n, folder));
        // Only a name nobody has is taken, and nothing that is there is ever written over.
        let took = if path.symlink_metadata().is_ok() { Err(ErrorKind::AlreadyExists.into()) } else if folder { fs::create_dir(&path) } else { OpenOptions::new().write(true).create_new(true).open(&path).map(drop) };
        match took {
            Ok(()) => break path,
            Err(e) if e.kind() == ErrorKind::AlreadyExists && n < 10_000 => n += 1,
            Err(e) => return Err(fail(e)),
        }
    };
    made.push(path.clone());
    // Copied and not moved: a file that is moved keeps the rights of the place it comes from, and the model might not get at it.
    if folder { copy_folder(&from, &path) } else { fs::copy(&from, &path).map(drop) }.map_err(fail)?;
    f.path = Some(path.to_string_lossy().into_owned());
    f.id.clear();
    Ok(f)
}

#[tauri::command(async)]
pub fn attach_new(app: AppHandle, name: String, size: u64, folder: bool) -> Result<Attached, String> { begin(&waiting(&app)?, &name, size, folder) }

#[tauri::command(async)]
pub fn attach_open(app: AppHandle, id: String, name: String, path: String) -> Result<(), String> { next(&waiting(&app)?, &id, &name, &path) }

/// The window sends the bytes as they are. What comes from a phone is text.
#[tauri::command(async)]
pub fn attach_part(request: Request<'_>) -> Result<(), String> {
    match request.body() {
        InvokeBody::Raw(bytes) => {
            let head = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
            piece(head("id"), head("at").parse().unwrap_or(u64::MAX), bytes)
        }
        InvokeBody::Json(v) => {
            let bytes = STANDARD.decode(v["data"].as_str().unwrap_or_default()).map_err(|_| "A piece of the file is damaged. Add it again.")?;
            piece(v["id"].as_str().unwrap_or_default(), v["at"].as_u64().unwrap_or(u64::MAX), &bytes)
        }
    }
}

#[tauri::command(async)]
pub fn attach_drop(app: AppHandle, id: String) {
    if let Ok(base) = waiting(&app) { forget(&base, &id); }
}

#[tauri::command(async)]
pub fn attach_place(app: AppHandle, folder: String, files: Vec<Attached>) -> Result<Vec<Attached>, String> {
    place(&waiting(&app)?, Path::new(folder.strip_prefix(r"\\?\").filter(|f| !f.starts_with("UNC")).unwrap_or(&folder)), files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(tag: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::current_dir().unwrap().join(format!("attach-test-{tag}-{}", std::process::id()));
        fs::create_dir_all(dir.join("chat")).unwrap();
        (dir.join("wait"), dir.join("chat"))
    }
    fn add(base: &Path, name: &str, text: &str) -> Attached {
        let f = begin(base, name, text.len() as u64, false).unwrap();
        let (a, b) = text.as_bytes().split_at(text.len() / 2);
        piece(&f.id, 0, a).unwrap();
        piece(&f.id, a.len() as u64, b).unwrap();
        f
    }
    fn read(f: &Attached) -> String { fs::read_to_string(f.path.as_ref().unwrap()).unwrap() }

    #[test]
    fn copies_go_to_the_chat_and_write_over_nothing() {
        let (base, chat) = here("copy");
        let sent = place(&base, &chat, vec![add(&base, "Tephra Test.xlsx", "one"), add(&base, "Größe & 東京.txt", "two"), add(&base, "Tephra Test.xlsx", "three")]).unwrap();
        assert_eq!(sent.iter().map(|f| Path::new(f.path.as_ref().unwrap()).file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["Tephra Test.xlsx", "Größe & 東京.txt", "Tephra Test (2).xlsx"]);
        assert_eq!(sent.iter().map(read).collect::<Vec<_>>(), ["one", "two", "three"]);
        assert_eq!((sent[2].name.as_str(), fs::read_dir(&base).unwrap().count()), ("Tephra Test.xlsx", 0));
        // A message that is sent again names the same copies, also after the folder got another name.
        assert_eq!(place(&base, &chat, sent.clone()).unwrap()[0].path, sent[0].path);
        let moved = chat.with_file_name("moved");
        fs::rename(&chat, &moved).unwrap();
        assert!(place(&base, &moved, sent.clone()).unwrap()[0].path.as_ref().unwrap().contains("moved"));
        fs::remove_file(moved.join("attachments").join("Tephra Test.xlsx")).unwrap();
        assert!(place(&base, &moved, sent).unwrap_err().contains("not there any more"));
        fs::remove_dir_all(base.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_folder_comes_whole_and_nothing_leads_out_of_it() {
        let (base, chat) = here("folder");
        let f = begin(&base, "My data", 9, true).unwrap();
        for (path, text) in [("a.txt", "a"), ("deep/er/b.txt", "b"), ("../../../out.txt", "c"), ("empty.txt", "")] {
            next(&base, &f.id, &f.name, path).unwrap();
            piece(&f.id, 0, text.as_bytes()).unwrap();
        }
        fs::create_dir_all(chat.join("attachments").join("My data")).unwrap();
        let to = PathBuf::from(place(&base, &chat, vec![f]).unwrap()[0].path.clone().unwrap());
        assert!(to.ends_with("My data (2)") && to.join("empty.txt").is_file());
        assert_eq!([to.join("a.txt"), to.join("deep/er/b.txt"), to.join("out.txt")].map(|p| fs::read_to_string(p).unwrap()), ["a", "b", "c"]);
        fs::remove_dir_all(base.parent().unwrap()).unwrap();
    }

    #[test]
    fn all_or_nothing_and_only_what_is_known() {
        let (base, chat) = here("nothing");
        let (good, gone) = (add(&base, "good.txt", "good"), add(&base, "gone.txt", "gone"));
        forget(&base, &gone.id);
        assert!(place(&base, &chat, vec![good.clone(), gone]).unwrap_err().contains("gone.txt"));
        assert!(!chat.join("attachments").exists());
        assert_eq!(read(&place(&base, &chat, vec![good]).unwrap()[0]), "good");
        // A piece twice, or one too far, is refused.
        let f = add(&base, "x", "1234");
        assert!(piece(&f.id, 0, b"1").is_err() && piece(&f.id, 9, b"1").is_err() && piece(&f.id, 4, b"5").is_ok());
        for id in ["", "..", "..\\..\\..\\chat00", "zzzzzzzzzzzzzzzz"] { assert!(place_of(&base, id).is_err() && next(&base, id, "a", "b").is_err()); }
        assert!(begin(&base, "huge.mp4", u64::MAX, false).unwrap_err().contains("not enough room"));
        // A file with the name of the folder is in the way, and stays.
        fs::remove_dir_all(chat.join("attachments")).unwrap();
        fs::write(chat.join("attachments"), "mine").unwrap();
        assert!(place(&base, &chat, vec![f]).unwrap_err().contains("Nothing was sent"));
        assert_eq!(fs::read_to_string(chat.join("attachments")).unwrap(), "mine");
        fs::remove_dir_all(base.parent().unwrap()).unwrap();
    }

    #[test]
    fn names_are_ones_windows_takes() {
        for (name, want) in [("a/b:c?.txt", "a_b_c_.txt"), ("con.txt", "_con.txt"), ("end. . ", "end"), ("  ", "file"), ("..", "file"), (".env", ".env"), ("no ending", "no ending")] { assert_eq!(clean(name), want, "{name}"); }
        let long = clean(&format!("{}.xlsx", "ä".repeat(300)));
        assert!(long.ends_with(".xlsx") && long.chars().count() == 120 && clean(&long) == long);
        assert_eq!((numbered("a.tar.gz", 2, false), numbered("v1.2", 3, true), numbered("a", 1, false)), ("a.tar (2).gz".into(), "v1.2 (3)".into(), "a".into()));
    }
}
