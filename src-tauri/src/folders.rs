//! Project folders that get another name. Windows gives each folder a number that stays the same when it is renamed or
//! moved on its drive, so the right one is found by that and never guessed by its name. Nothing here moves, replaces or
//! deletes anything but the one name the user changes.
use serde::Serialize;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::*;

struct Handle(HANDLE);
impl Drop for Handle { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
const ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

fn open(path: &str) -> Option<Handle> {
    let h = unsafe { CreateFileW(wide(path).as_ptr(), FILE_READ_ATTRIBUTES, ALL, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, std::ptr::null_mut()) };
    (h != INVALID_HANDLE_VALUE).then_some(Handle(h))
}
fn number(h: &Handle) -> Option<(u64, [u8; 16])> {
    unsafe {
        let mut about: FILE_ID_INFO = std::mem::zeroed();
        let ok = GetFileInformationByHandleEx(h.0, FileIdInfo, &mut about as *mut _ as _, size_of::<FILE_ID_INFO>() as u32);
        (ok != 0).then_some((about.VolumeSerialNumber, about.FileId.Identifier))
    }
}
fn write((drive, id): (u64, [u8; 16])) -> String { format!("{drive:016x}-{}", id.iter().map(|b| format!("{b:02x}")).collect::<String>()) }
fn read(s: &str) -> Option<(u64, [u8; 16])> {
    let (drive, id) = s.split_once('-').filter(|(d, i)| d.len() == 16 && i.len() == 32 && i.is_ascii())?;
    let mut out = [0; 16];
    for (n, b) in out.iter_mut().enumerate() { *b = u8::from_str_radix(&id[n * 2..n * 2 + 2], 16).ok()?; }
    Some((u64::from_str_radix(drive, 16).ok()?, out))
}

/// Whether a folder is there. One that cannot be looked at, as a drive is slow or closed to us, counts as there.
fn there(path: &str) -> bool {
    match std::fs::metadata(path) { Ok(m) => m.is_dir(), Err(e) => !matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) }
}

/// Where the folder with this number is now. One in the recycle bin is gone.
fn find(id: &str, was: &str) -> Option<String> {
    let (drive, number_) = read(id)?;
    let root = Path::new(was).ancestors().last()?.to_str()?;
    let hint = open(root)?;
    if number(&hint)?.0 != drive { return None; }
    unsafe {
        let mut which: FILE_ID_DESCRIPTOR = std::mem::zeroed();
        which.dwSize = size_of::<FILE_ID_DESCRIPTOR>() as u32;
        // NTFS uses the first half only, and wants to be asked that way.
        if number_[8..] == [0; 8] { which.Type = FileIdType; which.Anonymous.FileId = i64::from_le_bytes(number_[..8].try_into().unwrap()); }
        else { which.Type = ExtendedFileIdType; which.Anonymous.ExtendedFileId = FILE_ID_128 { Identifier: number_ }; }
        let h = OpenFileById(hint.0, &which, FILE_READ_ATTRIBUTES, ALL, std::ptr::null(), FILE_FLAG_BACKUP_SEMANTICS);
        if h == INVALID_HANDLE_VALUE { return None; }
        let h = Handle(h);
        let mut name = vec![0u16; 32_768];
        let n = GetFinalPathNameByHandleW(h.0, name.as_mut_ptr(), name.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) as usize;
        if n == 0 || n >= name.len() { return None; }
        let path = String::from_utf16(&name[..n]).ok()?;
        let path = match path.strip_prefix(r"\\?\UNC\") { Some(p) => format!(r"\\{p}"), None => path.strip_prefix(r"\\?\").unwrap_or(&path).to_string() };
        (!path.to_lowercase().contains(r"\$recycle.bin\") && std::fs::metadata(&path).is_ok_and(|m| m.is_dir())).then_some(path)
    }
}

#[derive(Serialize)]
pub struct Look { there: bool, id: Option<String>, now: Option<String> }

/// Whether a folder is where a chat left it, its number, and where it is now if it is not.
#[tauri::command(async)]
pub fn folder_look(path: String, id: Option<String>) -> Look {
    if there(&path) { return Look { there: true, id: open(&path).and_then(|h| number(&h)).map(write), now: None }; }
    Look { there: false, id: None, now: id.and_then(|id| find(&id, &path)) }
}

/// Gives a folder another name, in the same place. Windows refuses if something is in the way, and then nothing changed.
#[tauri::command(async)]
pub fn folder_rename(path: String, name: String) -> Result<String, String> {
    let name = name.trim();
    let first = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let taken = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")) && first.as_bytes()[3].is_ascii_digit());
    if name.is_empty() || name.ends_with('.') || taken || name.encode_utf16().count() > 200 || name.contains(|c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c)) {
        return Err(r#"Windows does not take that name. It cannot hold \ / : * ? " < > | or end with a dot."#.into());
    }
    let old = Path::new(&path);
    let (Some(parent), Some(was)) = (old.parent(), old.file_name()) else { return Err("That folder cannot be renamed.".into()) };
    if !old.is_dir() { return Err("That folder is not there any more.".into()); }
    if was == name { return Ok(path); }
    let new = parent.join(name).to_string_lossy().into_owned();
    // Without any flag, Windows never writes over something that has the name already.
    if unsafe { MoveFileExW(wide(&path).as_ptr(), wide(&new).as_ptr(), 0) } != 0 { return Ok(new); }
    Err(match unsafe { GetLastError() } {
        ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => format!("There is already something called {name} there. Nothing was changed."),
        ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION => "Another program is using this folder, or Windows does not allow it. Close what is open in it and try again. Nothing was changed.".into(),
        n => format!("Windows could not rename it (error {n}). Nothing was changed."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_a_folder_and_harms_nothing() {
        let base = std::env::current_dir().unwrap().join(format!("folder-test-{}", std::process::id()));
        let at = |n: &str| base.join(n).to_string_lossy().into_owned();
        std::fs::create_dir_all(base.join("one").join("inner")).unwrap();
        std::fs::write(base.join("one").join("file.txt"), "kept").unwrap();
        std::fs::create_dir(base.join("empty")).unwrap();
        let id = folder_look(at("one"), None).id.unwrap();
        // By the user, outside of Tephra, also into another folder.
        std::fs::rename(at("one"), at("two")).unwrap();
        assert_eq!(folder_look(at("one"), Some(id.clone())).now.unwrap(), at("two"));
        std::fs::rename(at("two"), at("empty\\three")).unwrap();
        assert_eq!(folder_look(at("one"), Some(id.clone())).now.unwrap(), at("empty\\three"));
        std::fs::rename(at("empty\\three"), at("one")).unwrap();
        // A new folder with the old name is another one.
        std::fs::rename(at("one"), at("two")).unwrap(); std::fs::create_dir(at("one")).unwrap();
        let other = folder_look(at("one"), Some(id.clone()));
        assert!(other.there && other.id.unwrap() != id);
        // By Tephra.
        assert!(folder_rename(at("two"), "one".into()).unwrap_err().contains("already"));
        assert!(Path::new(&at("one")).is_dir() && Path::new(&at("two\\file.txt")).is_file());
        for bad in ["", " ", "a/b", "a\\b", "..", "con", "nul.txt", "COM1", "x?", "end."] { assert!(folder_rename(at("two"), bad.into()).is_err(), "{bad}"); }
        assert_eq!(folder_rename(at("two"), "TWO".into()).unwrap(), at("TWO"));
        assert_eq!(folder_rename(at("TWO"), " Größe & 東京 ".into()).unwrap(), at("Größe & 東京"));
        assert_eq!(std::fs::read_to_string(at("Größe & 東京\\file.txt")).unwrap(), "kept");
        // With a file open in it, Windows says no.
        let held = std::fs::File::open(at("Größe & 東京\\file.txt")).unwrap();
        assert!(folder_rename(at("Größe & 東京"), "four".into()).unwrap_err().contains("Another program"));
        drop(held);
        assert!(folder_rename(at("gone"), "x".into()).is_err());
        assert!(folder_rename("C:\\".into(), "x".into()).is_err());
        std::fs::remove_dir_all(at("Größe & 東京")).unwrap();
        let gone = folder_look(at("Größe & 東京"), Some(id));
        assert!(!gone.there && gone.now.is_none());
        assert!(folder_look(at("nowhere"), Some("nonsense".into())).now.is_none());
        std::fs::remove_dir_all(base).unwrap();
    }
}
