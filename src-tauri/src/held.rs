//! Tells which file a window holds, and has a program let go of a file before an older version of it is written back.
//!
//! Word, Excel and PowerPoint say it themselves, through the objects they offer to screen readers. Most other programs show only
//! the name, without the folder. For those every file of that name that is at hand counts, and which one it was shows when
//! one of them changes on the disk. If there is none, that is said, never guessed.
use crate::quiet;
use std::{io, path::{Path, PathBuf}, sync::mpsc, time::{Duration, Instant}};
use windows::core::{Interface, GUID, HSTRING, PCWSTR};
use windows::Win32::{Foundation::{E_ABORT, HWND}, System::{Com::*, Variant::{VARIANT, VT_BOOL, VT_BSTR}}, UI::{Accessibility::*, Shell::{FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, IShellLinkW, SHCreateItemFromParsingName, ShellLink, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, TSF_DELETE_RECYCLE_IF_POSSIBLE}}};
use windows_sys::Win32::{Foundation::{ERROR_SUCCESS, LPARAM}, Storage::FileSystem::{MoveFileExW, MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH}, System::RestartManager::*, UI::{WindowsAndMessaging::{EnumChildWindows, EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, OBJID_NATIVEOM}}};

#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// This one, for certain. `unsaved` says that the window has changes which the disk has not.
    File { path: PathBuf, unsaved: bool },
    /// One of these, which all have the name the window shows.
    Perhaps { paths: Vec<PathBuf>, unsaved: bool },
    /// It has a file, but which one cannot be told.
    Unknown,
    Nothing,
}
impl Held {
    /// The files, and whether it is certain.
    pub fn paths(&self) -> Vec<(PathBuf, bool)> {
        match self { Held::File { path, .. } => vec![(path.clone(), true)], Held::Perhaps { paths, .. } => paths.iter().map(|p| (p.clone(), false)).collect(), _ => vec![] }
    }
}
/// Why a file was not put back.
#[derive(Debug)]
pub enum Trouble {
    /// This program has it open, or one that is not known.
    Held(String),
    /// The same, with changes that are not saved.
    Unsaved(String),
    /// It is no longer as it was a moment ago.
    Changed,
    Other(String),
}
impl From<io::Error> for Trouble {
    /// 32 and 33 are what Windows says of a file that another program has open.
    fn from(e: io::Error) -> Self { if matches!(e.raw_os_error(), Some(32 | 33)) { Trouble::Held(String::new()) } else { Trouble::Other(e.to_string()) } }
}

/// Asks other programs beside the work. None if they do not answer in time.
pub fn asking<T: Send + 'static>(longest: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _ = tell.send(f());
    });
    told.recv_timeout(longest).ok()
}

/// The programs that tell, by the class of their windows, with the class of the part inside that does, the way from there to what is
/// open, and the list that opens a file again.
const OFFICE: [(&str, &str, &str, &str, &str); 3] = [
    ("OpusApp", "_WwG", "Document", "Documents", "Word"),
    ("XLMAIN", "EXCEL7", "Parent", "Workbooks", "Excel"),
    ("PPTFrameClass", "paneClassDC", "Presentation", "Presentations", "PowerPoint"),
];

/// Asks one of them something, or has it do something. `more` is how often it is asked again if it turns the call away, as it does while it
/// is busy or a cell is written in. On the way of a click it is asked only once.
unsafe fn call(on: &IDispatch, name: &str, how: DISPATCH_FLAGS, with: &mut [VARIANT], more: u8) -> windows::core::Result<VARIANT> {
    let (word, mut id) = (HSTRING::from(name), 0);
    on.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(word.as_ptr()), 1, 0, &mut id)?;
    let what = DISPPARAMS { rgvarg: with.as_mut_ptr(), rgdispidNamedArgs: std::ptr::null_mut(), cArgs: with.len() as u32, cNamedArgs: 0 };
    let mut tries = 0;
    loop {
        let mut out = VARIANT::default();
        match on.Invoke(id, &GUID::zeroed(), 0, how, &what, Some(&mut out), None, None) {
            Ok(()) => return Ok(out),
            Err(_) if tries < more => { tries += 1; std::thread::sleep(Duration::from_millis(60)); }
            Err(e) => return Err(e),
        }
    }
}
unsafe fn get(on: &IDispatch, name: &str, more: u8) -> Option<VARIANT> { call(on, name, DISPATCH_PROPERTYGET, &mut [], more).ok() }
unsafe fn object(on: &IDispatch, name: &str, more: u8) -> Option<IDispatch> { IDispatch::try_from(&get(on, name, more)?).ok() }
unsafe fn words(on: &IDispatch, name: &str, more: u8) -> Option<String> {
    let v = get(on, name, more)?;
    if v.vt() != VT_BSTR { return None; }
    Some(v.Anonymous.Anonymous.Anonymous.bstrVal.to_string())
}
/// PowerPoint says yes with a number.
unsafe fn yes(on: &IDispatch, name: &str, more: u8) -> Option<bool> {
    let v = get(on, name, more)?;
    Some(if v.vt() == VT_BOOL { v.Anonymous.Anonymous.Anonymous.boolVal.0 != 0 } else { i32::try_from(&v).ok()? != 0 })
}

/// The part of a window with this class.
fn part(window: usize, class: &str) -> Option<usize> {
    unsafe extern "system" fn each(w: windows_sys::Win32::Foundation::HWND, to: LPARAM) -> i32 {
        let found = &mut *(to as *mut (String, usize));
        if quiet::class(w as usize) == found.0 { found.1 = w as usize; return 0; }
        1
    }
    let mut found = (class.to_string(), 0);
    unsafe { EnumChildWindows(window as _, Some(each), &mut found as *mut _ as LPARAM); }
    (found.1 != 0).then_some(found.1)
}
fn tops() -> Vec<usize> {
    unsafe extern "system" fn each(w: windows_sys::Win32::Foundation::HWND, to: LPARAM) -> i32 {
        if IsWindowVisible(w) != 0 { (*(to as *mut Vec<usize>)).push(w as usize); }
        1
    }
    let mut all: Vec<usize> = vec![];
    unsafe { EnumWindows(Some(each), &mut all as *mut _ as LPARAM); }
    all
}
pub fn title(window: usize) -> String {
    let mut name = [0u16; 512];
    let n = unsafe { GetWindowTextW(window as _, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

/// What a window of Word, Excel or PowerPoint has open. The outer None: it is no such window.
fn office(window: usize, more: u8) -> Option<Option<IDispatch>> {
    let class = quiet::class(window);
    let (_, inside, way, ..) = OFFICE.iter().find(|o| o.0 == class)?;
    let Some(pane) = part(window, inside) else { return Some(None) };
    Some(unsafe {
        let mut found = std::ptr::null_mut();
        AccessibleObjectFromWindow(HWND(pane as _), OBJID_NATIVEOM as u32, &IDispatch::IID, &mut found).ok().filter(|_| !found.is_null()).and_then(|_| object(&IDispatch::from_raw(found), way, more))
    })
}

/// Names that a title may show, the longest first: "a - b.txt - Notepad" is "a - b.txt".
fn names(title: &str) -> Vec<String> {
    let title = title.trim().trim_start_matches(['*', '\u{25cf}', ' ']).trim_end_matches('*').replace('\u{200b}', "");
    let mut out = vec![];
    let cuts = [" - ", " \u{2013} ", " \u{2014} "].iter().flat_map(|d| title.match_indices(d)).map(|(at, _)| at).chain([title.len()]);
    for at in cuts {
        let name = title[..at].trim().trim_end_matches('*').trim_matches('"').trim();
        let ending = Path::new(name).extension().and_then(|e| e.to_str());
        if ending.is_some_and(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()) && e.chars().any(|c| c.is_ascii_alphabetic())) { out.push(name.to_string()); }
    }
    out.sort_by_key(|n| std::cmp::Reverse(n.len()));
    out
}
/// A star or a dot before the name stands for changes that are not saved.
fn starred(title: &str) -> bool { title.trim_start().starts_with(['*', '\u{25cf}']) }

/// Where a shortcut leads.
fn leads(link: &Path) -> Option<PathBuf> {
    unsafe {
        let to: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        to.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let mut path = [0u16; 1024];
        to.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
        let n = path.iter().position(|c| *c == 0)?;
        (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&path[..n])))
    }
}
/// The file of a tab of Notepad in Windows 11, from the first part of what Notepad itself writes down of it: NP, a zero, a one for a tab
/// with a file, the length of the path, and the path. Microsoft does not describe this, so it is only one more place to look.
fn tab(bytes: &[u8]) -> Option<PathBuf> {
    if !bytes.starts_with(b"NP") || bytes.get(3) != Some(&1) { return None; }
    let (mut length, mut at, mut shift) = (0usize, 4, 0);
    loop {
        let b = *bytes.get(at)?;
        (length, at) = (length | ((b & 0x7f) as usize) << shift, at + 1);
        if b & 0x80 == 0 { break; }
        shift += 7;
        if shift > 14 { return None; }
    }
    let path: Vec<u16> = bytes.get(at..at + length * 2)?.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(PathBuf::from(String::from_utf16(&path).ok()?)).filter(|p| p.is_absolute())
}
fn tabs() -> Vec<PathBuf> {
    use std::io::Read;
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return vec![] };
    let folder = PathBuf::from(local).join("Packages\\Microsoft.WindowsNotepad_8wekyb3d8bbwe\\LocalState\\TabState");
    std::fs::read_dir(folder).into_iter().flatten().flatten().take(300).filter_map(|f| {
        // Only the path is read, not what the user wrote there.
        let mut start = vec![];
        std::fs::File::open(f.path()).ok()?.take(2100).read_to_end(&mut start).ok()?;
        tab(&start)
    }).collect()
}
/// Files with this name that the program was started with, that were used lately, or that lie in one of these folders.
fn at_hand(window: usize, name: &str, near: &[PathBuf]) -> Vec<PathBuf> {
    let low = name.to_lowercase();
    let mut all: Vec<PathBuf> = near.iter().map(|f| f.join(name)).collect();
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window as _, &mut id); }
    let id = sysinfo::Pid::from_u32(id);
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[id]), false, sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always));
    if let Some(p) = system.process(id) { all.extend(p.cmd().iter().skip(1).map(PathBuf::from)); }
    if let Some(recent) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Recent")) {
        let links = std::fs::read_dir(recent).into_iter().flatten().flatten().map(|f| f.path());
        all.extend(links.filter(|l| l.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with(&low))).take(12).filter_map(|l| leads(&l)));
    }
    if quiet::class(window) == "Notepad" { all.extend(tabs()); }
    let mut seen = std::collections::HashSet::new();
    all.retain(|p| p.is_absolute() && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == low) && seen.insert(p.to_string_lossy().to_lowercase()) && p.is_file());
    all.truncate(8);
    all
}

/// Programs whose titles show pages, folders or commands, not files they write.
const OTHERS: [&str; 14] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "explorer.exe", "windowsterminal.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "tephra.exe", "taskmgr.exe", "applicationframehost.exe"];
/// Whether windows of this program may hold a file at all. For others nothing has to be looked up.
pub fn may(program: &str) -> bool { !OTHERS.contains(&program) }
/// Which file a window holds. `near` are folders the model works in.
/// Whether an Office window holds something that was never saved, so that it has a name only, such as Book1.
pub fn nameless(window: usize) -> bool {
    asking(Duration::from_millis(700), move || {
        match office(window, 0) { Some(Some(open)) if unsafe { words(&open, "FullName", 0) }.is_some_and(|n| !n.contains(['/', '\\'])) => Held::Nothing, _ => Held::Unknown }
    }) == Some(Held::Nothing)
}
pub fn file(window: usize, program: &str, near: &[PathBuf]) -> Held {
    let near = near.to_vec();
    if !may(program) { return Held::Nothing; }
    asking(Duration::from_millis(1500), move || {
        if let Some(open) = office(window, 0) {
            // While a cell is written in or a dialog waits, it does not say.
            let Some(open) = open else { return Held::Unknown };
            let (Some(name), saved) = (unsafe { words(&open, "FullName", 0) }, unsafe { yes(&open, "Saved", 0) }) else { return Held::Unknown };
            // One that was never saved has only a name, and one in the cloud an address.
            let path = PathBuf::from(&name);
            if path.is_absolute() && path.is_file() { return Held::File { path, unsaved: saved != Some(true) }; }
            return if name.contains(['/', '\\']) { Held::Unknown } else { Held::Nothing };
        }
        let title = title(window);
        let (names, unsaved) = (names(&title), starred(&title));
        for name in &names {
            let path = PathBuf::from(name);
            if path.is_absolute() && path.is_file() { return Held::File { path, unsaved }; }
        }
        for name in names.iter().filter(|n| !n.contains(['\\', '/'])) {
            let paths = at_hand(window, name, &near);
            if !paths.is_empty() { return Held::Perhaps { paths, unsaved }; }
        }
        if names.is_empty() { Held::Nothing } else { Held::Unknown }
    }).unwrap_or(Held::Unknown)
}

/// The words of a text file, with every end of a line the same. None if it is not text for certain.
fn plain(bytes: &[u8]) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16(&bytes[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>()).ok();
    let text = match bytes { [0xff, 0xfe, ..] => wide(u16::from_le_bytes)?, [0xfe, 0xff, ..] => wide(u16::from_be_bytes)?, [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8(rest.to_vec()).ok()?, _ => String::from_utf8(bytes.to_vec()).ok()? };
    Some(level(&text))
}
fn level(text: &str) -> String { text.replace("\r\n", "\n").replace('\r', "\n").trim_end_matches(['\n', '\0']).to_string() }
/// Whether a window shows the text of this file. None if one of the two cannot be read.
pub fn shows(window: usize, file: &Path) -> Option<bool> {
    const LONG: i32 = 1_000_000;
    let there = plain(&std::fs::metadata(file).ok().filter(|m| m.len() < LONG as u64).and_then(|_| std::fs::read(file).ok())?)?;
    let text = asking(Duration::from_millis(1500), move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let root = uia.ElementFromHandle(HWND(window as _)).ok()?;
        [UIA_DocumentControlTypeId, UIA_EditControlTypeId].iter().find_map(|kind| {
            let e = root.FindFirst(TreeScope_Descendants, &uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0)).ok()?).ok()?;
            Some(e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?.DocumentRange().ok()?.GetText(LONG).ok()?.to_string())
        })
    })??;
    // An empty one proves nothing.
    (!there.is_empty()).then(|| level(&text) == there)
}

/// Whether Notepad has a tab with this name. It keeps its own text, and would write that over what is put back.
fn in_notepad(name: &str) -> bool {
    let low = name.to_lowercase();
    tops().into_iter().filter(|w| quiet::class(*w) == "Notepad").any(|w| title(w).to_lowercase().contains(&low) || unsafe {
        (|| {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let tab = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0)).ok()?;
            let all = uia.ElementFromHandle(HWND(w as _)).ok()?.FindAll(TreeScope_Descendants, &tab).ok()?;
            Some((0..all.Length().ok()?).any(|n| all.GetElement(n).and_then(|e| e.CurrentName()).is_ok_and(|t| t.to_string().to_lowercase().contains(&low))))
        })().unwrap_or(false)
    })
}
/// The programs that have a file open, in the words of Windows.
pub fn who_has(path: &Path) -> String {
    let name: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
    let (mut session, mut word) = (0, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
    let mut by = vec![];
    unsafe {
        if RmStartSession(&mut session, 0, word.as_mut_ptr()) != ERROR_SUCCESS { return String::new(); }
        if RmRegisterResources(session, 1, &name.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == ERROR_SUCCESS {
            let mut list = [RM_PROCESS_INFO::default(); 8];
            let (mut need, mut n, mut why) = (0, list.len() as u32, 0);
            if RmGetList(session, &mut need, &mut n, list.as_mut_ptr(), &mut why) == ERROR_SUCCESS {
                by = list[..n as usize].iter().map(|p| String::from_utf16_lossy(&p.strAppName[..p.strAppName.iter().position(|c| *c == 0).unwrap_or(0)])).collect();
            }
        }
        RmEndSession(session);
    }
    by.dedup();
    by.join(", ")
}

/// Carries out a change to a file once no program would write its own version over it again. Word, Excel and PowerPoint close it, if
/// all in it is saved, and open it again after. Needs a thread that may ask other programs.
pub fn let_go(path: &Path, put: &mut dyn FnMut() -> Result<(), Trouble>) -> Result<(), Trouble> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if in_notepad(&name) { return Err(Trouble::Held("Notepad".into())); }
    let low = path.to_string_lossy().to_lowercase();
    let found = tops().into_iter().find_map(|w| {
        let open = office(w, 4)??;
        let of = OFFICE.iter().find(|o| o.0 == quiet::class(w))?;
        unsafe { words(&open, "FullName", 4) }.filter(|n| n.to_lowercase() == low).map(|_| (open, of))
    });
    let Some((open, (_, _, _, list, program))) = found else { return put() };
    unsafe {
        if yes(&open, "Saved", 4) != Some(true) { return Err(Trouble::Unsaved(program.to_string())); }
        let held = || Trouble::Held(program.to_string());
        let list = object(&open, "Application", 4).and_then(|a| object(&a, list, 4)).ok_or_else(held)?;
        // The first thing they ask is whether to save: 0 is no. PowerPoint does not ask.
        let mut no = [VARIANT::from(0i32)];
        call(&open, "Close", DISPATCH_METHOD, if *program == "PowerPoint" { &mut [] } else { &mut no }, 4).map_err(|_| held())?;
        drop(open);
        let began = Instant::now();
        let done = loop {
            // It takes a moment until the file is free.
            match put() { Err(Trouble::Held(_)) if began.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(100)), done => break done }
        };
        if path.is_file() { let _ = call(&list, "Open", DISPATCH_METHOD, &mut [VARIANT::from(&*path.to_string_lossy())], 4); }
        done
    }
}

/// Moves a file to another place, also on another drive. Never over a file that is there.
pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() { std::fs::create_dir_all(folder)?; }
    let wide = |p: &Path| p.to_string_lossy().encode_utf16().chain([0]).collect::<Vec<u16>>();
    if unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) } == 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

/// Stops Windows before it deletes something for good. It says beforehand whether an item goes to the recycle bin, which one in a network, on a
/// stick or larger than the bin does not.
#[windows_core::implement(IFileOperationProgressSink)]
struct OnlyToTheBin;
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for OnlyToTheBin_Impl {
    fn StartOperations(&self) -> windows_core::Result<()> { Ok(()) }
    fn FinishOperations(&self, _: windows_core::HRESULT) -> windows_core::Result<()> { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostRenameItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: &PCWSTR, _: windows_core::HRESULT, _: windows_core::Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn PreMoveItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: windows_core::Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostMoveItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: windows_core::Ref<IShellItem>, _: &PCWSTR, _: windows_core::HRESULT, _: windows_core::Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn PreCopyItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: windows_core::Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostCopyItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: windows_core::Ref<IShellItem>, _: &PCWSTR, _: windows_core::HRESULT, _: windows_core::Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn PreDeleteItem(&self, how: u32, _: windows_core::Ref<IShellItem>) -> windows_core::Result<()> { if goes_to_bin(how) { Ok(()) } else { Err(windows_core::Error::from_hresult(E_ABORT)) } }
    fn PostDeleteItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: windows_core::HRESULT, _: windows_core::Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn PreNewItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> { Ok(()) }
    fn PostNewItem(&self, _: u32, _: windows_core::Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: windows_core::HRESULT, _: windows_core::Ref<IShellItem>) -> windows_core::Result<()> { Ok(()) }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows_core::Result<()> { Ok(()) }
    fn ResetTimer(&self) -> windows_core::Result<()> { Ok(()) }
    fn PauseTimer(&self) -> windows_core::Result<()> { Ok(()) }
    fn ResumeTimer(&self) -> windows_core::Result<()> { Ok(()) }
}
fn goes_to_bin(how: u32) -> bool { how & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0 }

/// Moves a file to the recycle bin. Where there is none, it stays where it is.
pub fn bin(path: &Path) -> io::Result<()> {
    // A test leaves nothing there.
    if cfg!(test) { return std::fs::remove_file(path); }
    to_bin(path)
}
fn to_bin(path: &Path) -> io::Result<()> {
    let (tell, told) = mpsc::channel();
    let file = path.to_path_buf();
    // Windows wants a thread of another kind for this than for asking Word.
    std::thread::spawn(move || {
        let done = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            (|| -> windows_core::Result<()> {
                let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                work.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(file.as_path()), None)?;
                let only: IFileOperationProgressSink = OnlyToTheBin.into();
                work.DeleteItem(&item, &only)?;
                work.PerformOperations()
            })()
        };
        let _ = tell.send(done.is_ok());
    });
    let answered = told.recv_timeout(Duration::from_secs(10)).is_ok();
    if path.exists() { return Err(io::Error::other(if answered { "there is no recycle bin for it, so it stays where it is" } else { "Windows did not answer, so it stays where it is" })); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_shows_the_name_of_its_file() {
        assert_eq!(names("*notes.txt - Notepad"), ["notes.txt"]);
        assert_eq!(names("a - b.txt - Notepad"), ["a - b.txt"]);
        assert_eq!(names("C:\\x y\\a.csv - Editor"), ["C:\\x y\\a.csv"]);
        assert!(names("Untitled - Notepad").is_empty() && names("Version 3.10").is_empty() && names("").is_empty());
        assert!(starred("*notes.txt - Notepad") && !starred("notes.txt - Notepad"));
    }
    #[test]
    fn the_path_of_a_tab_is_read() {
        let path = "C:\\Büro\\notes.txt";
        let wide: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let file = |flag: u8, n: usize| [b"NP\0".as_slice(), &[flag, n as u8], &wide, &[5, 1, 2]].concat();
        let length = path.encode_utf16().count();
        assert_eq!(tab(&file(1, length)), Some(PathBuf::from(path)));
        assert_eq!((tab(&file(0, length)), tab(&file(1, 90)), tab(b"NP"), tab(b"")), (None, None, None, None));
        // A long path has its length in two bytes.
        let long = format!("C:\\{}.txt", "a".repeat(200));
        let mut bytes = b"NP\0\x01".to_vec();
        bytes.extend([(long.len() & 0x7f) as u8 | 0x80, (long.len() >> 7) as u8]);
        bytes.extend(long.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(tab(&bytes), Some(PathBuf::from(long)));
    }
    #[test]
    fn text_is_the_same_whatever_ends_its_lines() {
        assert_eq!(plain(b"a\r\nb\r\n"), Some(level("a\rb")));
        assert_eq!(plain(&[0xff, 0xfe, b'a', 0, b'\n', 0]), Some("a".into()));
        assert_eq!(plain(&[0x61, 0xe4]), None);
    }
    #[test]
    fn a_file_that_is_open_elsewhere_is_told_from_other_trouble() {
        assert!(matches!(Trouble::from(io::Error::from_raw_os_error(32)), Trouble::Held(_)));
        assert!(matches!(Trouble::from(io::Error::from_raw_os_error(5)), Trouble::Other(_)));
    }
    #[test]
    fn nothing_is_moved_over_another_file() {
        let folder = std::env::temp_dir().join(format!("tephra-shift-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (a, b, c) = (folder.join("a"), folder.join("b"), folder.join("new/c"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(shift(&a, &b).is_err() && std::fs::read_to_string(&b).unwrap() == "b" && a.exists());
        shift(&a, &c).unwrap();
        assert!(!a.exists() && std::fs::read_to_string(&c).unwrap() == "a");
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn what_windows_would_delete_for_good_is_left() {
        assert!(goes_to_bin(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 | 2) && !goes_to_bin(0) && !goes_to_bin(2));
    }
    #[test]
    fn a_browser_or_a_console_is_not_asked() {
        assert!(!may("msedge.exe") && !may("cmd.exe") && may("notepad.exe") && may("winword.exe"));
    }
    /// For real, by hand: `TEPHRA_BIN` is a new file. One on a drive with a recycle bin goes, one in a network stays.
    #[test]
    #[ignore]
    fn a_file_goes_to_the_bin_or_stays() {
        let file = PathBuf::from(std::env::var("TEPHRA_BIN").expect("TEPHRA_BIN is a new file"));
        std::fs::write(&file, "bin").unwrap();
        let done = to_bin(&file);
        println!("BIN {done:?}, there: {}", file.exists());
        assert_ne!(done.is_ok(), file.exists());
    }
    /// Needs Word and Excel, so it is started by hand on the hidden desktop: `TEPHRA_HELD` is the file one of them has open.
    #[test]
    #[ignore]
    fn office_tells_its_file_and_opens_the_old_one_again() {
        let path = PathBuf::from(std::env::var("TEPHRA_HELD").expect("TEPHRA_HELD is the open file"));
        let window = || tops().into_iter().find(|w| OFFICE.iter().any(|o| o.0 == quiet::class(*w))).expect("its window");
        assert_eq!(file(window(), "", &[]), Held::File { path: path.clone(), unsaved: false });
        let mut done = false;
        let (p, old) = (path.clone(), std::fs::read(&path).unwrap());
        asking(Duration::from_secs(15), move || let_go(&p, &mut || { std::fs::write(&p, &old)?; done = true; Ok(()) }).map(|_| done)).expect("an answer").expect("put back");
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(file(window(), "", &[]), Held::File { path, unsaved: false });
    }
}
