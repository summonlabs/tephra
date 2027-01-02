//! Lets the model see and use this PC. Codex runs `tephra --computer <folder>` as an MCP server; it passes each
//! request to the Windows controller of NVIDIA NOCA, which takes the pictures and moves the mouse and keyboard.

use base64::{prelude::BASE64_STANDARD, Engine};
use image::codecs::jpeg::JpegEncoder;
use serde_json::{json, Value};
use crate::{closeup::{self, Tries}, quiet::{self, Way}, rounds::{Act, Circles, Rounds}, settle::{self, Settle}, spots};
use std::{collections::{BTreeMap, BTreeSet, HashSet}, fs, hash::{DefaultHasher, Hash, Hasher}, io::{BufRead, Write}, net::TcpListener, path::{Path, PathBuf}, process::{Child, Command, Stdio}, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, mpsc, Arc, Mutex}, thread::{sleep, JoinHandle}, time::{Duration, Instant, SystemTime}};
use crate::patch::{change, shrink, Patch};
use crate::{ask, clip, draw, edge, held, keep, lessons, pointer, sound, veil, windows as places};
use tauri::{ipc::Channel, AppHandle, Manager};
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::*,
    System::{JobObjects::*, Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION}},
    UI::{
        HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        Input::KeyboardAndMouse::{GetAsyncKeyState, SendInput, INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTUP, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT},
        WindowsAndMessaging::{AllowSetForegroundWindow, GetWindow, GetWindowLongPtrW, GWL_STYLE, GWL_EXSTYLE, GW_OWNER, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, GetGUIThreadInfo, GUITHREADINFO, GUI_INMOVESIZE, EnumWindows, IsHungAppWindow, IsIconic, IsWindowVisible, IsZoomed, ShowWindowAsync, SW_MINIMIZE, SW_RESTORE, GetAncestor, GetClientRect, GA_ROOT, DrawIconEx, GetCursorInfo, GetCursorPos, SetCursorPos, GetForegroundWindow, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO, MONITORINFOF_PRIMARY, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindow, SetForegroundWindow, WindowFromPoint, ASFW_ANY},
    },
};

const VERSION: &str = "v0.0.2";
const NAME: &str = "noca-controllers-windows-v0.0.2.zip";
const SUM: &str = "73fd1a38102a38001b18d332de8462431d3c8d9b6a5e16d65efc35ea933c7843";
const PROGRAM: &str = "computer_controller.exe";

/// Where NVIDIA's controller goes once it is downloaded.
pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(text)?.join("computer").join(VERSION))
}

#[tauri::command(async)]
pub fn computer_ready(app: AppHandle) -> Result<bool, String> {
    Ok(folder(&app)?.join(PROGRAM).is_file())
}

/// The switch is a file, which the tools look for before every action. It lies beside the controller's folder, as a new
/// version replaces that one.
fn switch(folder: &Path) -> PathBuf { folder.with_file_name("on") }

/// When the user last wrote to a model at work. That ends a wait, so that the message is read at once.
fn spoke(folder: &Path) -> Option<SystemTime> { fs::metadata(folder.with_file_name("spoke")).and_then(|m| m.modified()).ok() }
/// When the model had last read all that the user wrote to it.
fn heard(folder: &Path) -> Option<SystemTime> { fs::metadata(folder.with_file_name("heard")).and_then(|m| m.modified()).ok() }

/// A message to a model at work that it has not read yet.
struct Waiting { id: u64, session: String, words: String, folder: PathBuf, since: Instant }
/// The oldest first. The files are written under this lock, so that their times are in the order in which things happened.
static WAITING: Mutex<Vec<Waiting>> = Mutex::new(vec![]);
/// The messages that wait in a session, by number and words.
pub fn waiting(session: &str) -> Vec<(u64, String)> {
    WAITING.lock().unwrap().iter().filter(|w| w.session == session).map(|w| (w.id, w.words.clone())).collect()
}
/// The model has read these messages. Only when none is left may its hands go on.
pub fn were_read(ids: &[u64]) {
    let mut all = WAITING.lock().unwrap();
    let Some(folder) = all.iter().find(|w| ids.contains(&w.id)).map(|w| w.folder.clone()) else { return };
    all.retain(|w| !ids.contains(&w.id));
    if all.is_empty() { let _ = stamp(&folder.with_file_name("heard")); }
}

/// Marks a moment by the time of a file. Windows leaves that time as it was when an empty file is written empty again, so there
/// has to be something in it.
fn stamp(file: &Path) -> std::io::Result<()> { fs::write(file, "now") }

/// The user writes to a model at work. The window says so `before` it hands the message over and `after` that, or that it was `never`
/// handed over. Without words, none of that session waits any more.
#[tauri::command(async)]
pub fn computer_spoke(app: AppHandle, session: String, words: String, moment: String) -> Result<(), String> {
    spoken(&folder(&app)?, &session, &words, &moment)
}
fn spoken(folder: &Path, session: &str, words: &str, moment: &str) -> Result<(), String> {
    /// One that was lost on the way must not hold up all others for ever.
    const LOST: Duration = Duration::from_secs(600);
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let file = folder.with_file_name("spoke");
    let ready = file.parent().is_some_and(Path::is_dir);
    let mut all = WAITING.lock().unwrap();
    let mine = |w: &Waiting| w.session == session && (w.words == words || moment == "never" && words.is_empty());
    match moment {
        "before" => {
            all.retain(|w| w.since.elapsed() < LOST);
            all.push(Waiting { id: COUNT.fetch_add(1, Ordering::Relaxed), session: session.into(), words: words.into(), folder: folder.into(), since: Instant::now() });
            if ready { stamp(&file).map_err(text)?; }
            let _ = fs::remove_file(file.with_file_name("talks"));
        }
        // An action that ended in between has answered without the message. If the model has read it by now, nothing is left to say.
        "after" => if ready && all.iter().any(mine) { stamp(&file).map_err(text)?; },
        _ => {
            let gone: Vec<u64> = all.iter().filter(|w| mine(w)).map(|w| w.id).collect();
            drop(all);
            were_read(&gone);
        }
    }
    Ok(())
}

/// What the user said last, for what must not happen without their yes.
#[tauri::command(async)]
pub fn computer_said(app: AppHandle, words: String) -> Result<(), String> {
    let file = folder(&app)?.with_file_name("said");
    if file.parent().is_some_and(Path::is_dir) { fs::write(file, words.chars().take(600).collect::<String>()).map_err(text)?; }
    Ok(())
}
/// Whether these words are a plain yes to deleting. One that also holds back is none: "Wait, wait. Just delete. Just close the window" put 75
/// files into the recycle bin.
fn agrees(words: &str) -> bool {
    const YES: &[&str] = &["yes", "yeah", "yep", "yup", "sure", "ok", "okay", "delete", "remove", "confirm", "confirmed", "absolutely", "definitely", "correct", "ahead"];
    const NO: &[&str] = &["no", "nope", "not", "don't", "dont", "wait", "stop", "close", "keep", "cancel", "hold", "never", "hang", "undo", "leave", "instead", "only", "except", "but"];
    let all: Vec<String> = words.to_lowercase().replace('\u{2019}', "'").split(|c: char| !c.is_alphanumeric() && c != '\'').map(String::from).filter(|w| !w.is_empty()).collect();
    let has = |of: &[&str]| all.iter().any(|w| of.contains(&w.as_str()));
    !has(NO) && (has(YES) || all.windows(2).any(|w| w[0] == "do" && w[1] == "it"))
}
/// More files than this are not deleted without a yes that came after the question.
const FEW: usize = 3;

/// The titles of the open windows, whose names a voice may mean.
#[tauri::command(async)]
pub fn window_names() -> Vec<String> { windows().into_iter().map(title).filter(|t| t != "(no title)").take(60).collect() }

/// Hands-free, the window says again and again that words are being heard. The model's hands rest meanwhile, so that it does
/// not go on with what the user is just talking about.
#[tauri::command(async)]
pub fn computer_hears(app: AppHandle, on: bool) -> Result<(), String> {
    let file = folder(&app)?.with_file_name("talks");
    if !on { let _ = fs::remove_file(file); } else if file.parent().is_some_and(Path::is_dir) { stamp(&file).map_err(text)?; }
    Ok(())
}
/// Whether the user is talking right now. A window that no longer says so counts as silent.
fn talks(folder: &Path) -> bool {
    fs::metadata(folder.with_file_name("talks")).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e < Duration::from_millis(2500)))
}
/// A script is cut off after 10 seconds, so a longer talk is waited for with the tool that is made for it.
const HEARS: Duration = Duration::from_secs(7);
const TALKING: &str = "Nothing was done: the user is talking to you right now. Call wait with 60 seconds. It ends as soon as they are done. ";

/// Whether the user wrote something that the model has not read. Codex hands it over with the answer to the next call.
fn unread(spoke: Option<SystemTime>, told: SystemTime) -> bool { spoke.is_some_and(|at| at > told) }
const UNREAD: &str = "Nothing was done: the user wrote to you while you were deciding this. Read that first. What they said last counts over anything older it does not fit with, also over earlier wishes that are not done yet. If this is still right after that, do it again. ";

/// Turns the tools on or off, at once and for every session.
#[tauri::command(async)]
pub fn computer_switch(app: AppHandle, on: bool) -> Result<(), String> {
    let file = switch(&folder(&app)?);
    if on {
        fs::create_dir_all(file.parent().unwrap()).and_then(|_| fs::write(&file, "")).map_err(|e| format!("Use this PC could not be turned on: {e}"))
    } else if file.exists() {
        fs::remove_file(&file).map_err(|e| format!("Use this PC could not be turned off: {e}"))
    } else { Ok(()) }
}

/// Fetches NVIDIA's controller once, checks it, and keeps the part that sees and uses the screen with its licences.
#[tauri::command(async)]
pub fn computer_download(app: AppHandle, progress: Channel<[u64; 2]>) -> Result<(), String> {
    let folder = folder(&app)?;
    let work = folder.with_extension("new");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(text)?;
    let got = crate::engines::download::<sha2::Sha256>(&format!("https://github.com/NVIDIA/NOCA/releases/download/{VERSION}/{NAME}"), &work.join(NAME), &progress).and_then(|sum| {
        let sum: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        if sum != SUM { return Err("the download was damaged, so it was thrown away".into()); }
        unpack(&work)?;
        let _ = fs::remove_dir_all(&folder);
        // Virus scanners hold new programs open for a moment.
        let mut tries = 0;
        while let Err(e) = fs::rename(&work, &folder) {
            tries += 1;
            if tries > 20 { return Err(format!("could not put computer control in place: {e}")); }
            sleep(Duration::from_millis(500));
        }
        Ok(())
    });
    if got.is_err() { let _ = fs::remove_dir_all(&work); }
    got
}

/// The tar in Windows also reads zip files.
fn unpack(work: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let tar = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32\\tar.exe");
    let done = Command::new(tar).creation_flags(0x0800_0000).current_dir(work).args(["-xf", NAME, PROGRAM, "LICENSE", "NOTICE", "THIRD-PARTY.txt", "third_party"]).output().map_err(text)?;
    if !done.status.success() || !work.join(PROGRAM).is_file() { return Err(format!("could not unpack computer control: {}", String::from_utf8_lossy(&done.stderr).trim())); }
    fs::remove_file(work.join(NAME)).map_err(text)
}

/// How the model's own cursor looks, or that it has none. The helper reads it again and again.
#[tauri::command]
pub fn computer_pointer(app: AppHandle, choice: Value) -> Result<(), String> {
    let file = pointer::file(&folder(&app)?);
    // Without the controller there is no folder yet, and nothing that would draw a cursor.
    if file.parent().is_some_and(Path::is_dir) { fs::write(file, choice.to_string()).map_err(text)?; }
    Ok(())
}

/// The title of the window the model works in unseen, if the user minimized it.
#[tauri::command(async)]
pub fn computer_hidden(app: AppHandle) -> Option<String> { veil::hidden(&folder(&app).ok()?) }

/// After a click on Approve, Tephra is in front. This lets the bridge put the window the model was using back there.
#[tauri::command]
pub fn computer_step_back() {
    unsafe { AllowSetForegroundWindow(ASFW_ANY); }
}

/// Each running copy of the screen tools leaves its last answer in a file of this name, for the relay. Codex cuts the
/// pictures short in what it reports.
const ANSWER: &str = "answer-";
fn answers(folder: &Path) -> Vec<PathBuf> {
    let named = |p: &PathBuf| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(ANSWER));
    fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(named).collect()
}
/// The whole answer whose first picture starts like this.
pub fn whole_answer(folder: &Path, start: &str) -> Option<Value> {
    answers(folder).iter().filter_map(|p| serde_json::from_slice::<Value>(&fs::read(p).ok()?).ok()).find(|a| a[0]["data"].as_str().is_some_and(|d| d.starts_with(start)))
}
/// Clears what copies that were ended by force left behind.
pub fn forget_answers(folder: &Path) { for p in answers(folder) { let _ = fs::remove_file(p); } }

/// Stands after every picture; the relay knows them by it.
pub const IN_FRONT: &str = "Window in front, which gets the keys:";
/// Stands in the line under every close-up.
pub const CLOSE_UP: &str = "is a close-up of the same screen around";
/// The longest side of a picture for the model. Points come back in its pixels.
/// Measured on Muse Glimmer: at 1600 it hits more small buttons than at 1920 and reads the picture a quarter faster.
const LONGEST: u32 = 1600;
/// Stands for text that is in its field already, so that nothing is left to do.
const FILLED: &str = "filled";
/// The wait between typed characters. Without one, Windows 11's Notepad writes the last character over and over.
const KEY_GAP: u64 = 15;
/// Every action starts from a picture the controller took itself, which it forgets after 30 seconds. Its picture from
/// after the last action serves for the next one, unless it is older than this.
const FRESH: Duration = Duration::from_secs(20);
const STEPS: usize = 10;
const PAUSED: Duration = Duration::from_secs(8);
/// The same for a wait that presses nothing. A model once spent minutes in front of a clock that stood still.
const DEAD: Duration = Duration::from_secs(3);
/// What the controller needs between two actions of one request.
const GAP: Duration = Duration::from_millis(60);
/// How long a key is held, in milliseconds. A game looks at it once per frame and misses a shorter one.
const HOLD: u64 = 80;
/// How long a click is held.
const PRESS: u64 = 110;
/// The most text typed at once, so that it ends well before the controller gives up after two minutes.
const TYPED: usize = 2000;

/// How the controller is spoken to.
#[derive(Clone)]
struct Line { agent: ureq::Agent, base: String, token: String, desktop: String }

/// Refused means that nothing was done. After any other failure that is not known.
#[derive(Debug, PartialEq)]
enum Fault { Refused(String), Broken(String) }
impl From<Fault> for String { fn from(f: Fault) -> String { match f { Fault::Refused(s) | Fault::Broken(s) => s } } }

/// How the titles of browser windows end. Before that comes the name of a page, and a page about a program is not the program.
const BROWSERS: [&str; 8] = ["google chrome", "chromium", "microsoft edge", "mozilla firefox", "mozilla firefox private browsing", "brave", "opera", "vivaldi"];
/// How well an open window fits the name of a program, 0 the best: it is called so, it ends in the name as "a.csv - Excel" does or its
/// program is called so, it begins with the name, or the name of its program ends so. `program` is empty for a window that is not a main one.
fn fits_app(title: &str, program: &str, words: &str) -> Option<u8> {
    // Edge puts a mark without width into its own name.
    let title = title.to_lowercase().replace('\u{200b}', "");
    let ends = |name: &str| title.strip_suffix(name).is_some_and(|t| [" - ", " \u{2013} ", " \u{2014} "].iter().any(|d| t.ends_with(d)));
    let words = words.trim().to_lowercase();
    [words.as_str(), places::strip_vendor(&words)].into_iter().filter(|w| !w.is_empty()).filter_map(|w| {
        if title == w { Some(0) }
        else if ends(w) || program.strip_suffix(".exe") == Some(w) { Some(1) }
        else if title.starts_with(w) && !BROWSERS.iter().any(|b| ends(b)) { Some(2) }
        // A page in a window of its own does not say Edge, but msedge.exe does.
        else if w.len() > 3 && program.strip_suffix(".exe").is_some_and(|p| p.ends_with(w)) { Some(3) }
        else { None }
    }).min()
}
/// The shortcut for a name in the Start menu, or the app of exactly that name, which comes before a shortcut that only begins with it:
/// "Notepad" opened Notepad++.
fn in_start_menu(words: &str) -> (Option<PathBuf>, Option<(String, String)>) {
    let link = places::shortcut(&places::start_menu(), words);
    if link.as_ref().is_none_or(|l| l.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(words))) { return (link, None); }
    match places::match_start_app(&places::start_apps(), words, true) { Some(app) => (None, Some(app)), None => (link, None) }
}
/// The open window of a program, a main one before the messages it shows.
fn app_window(words: &str) -> Option<usize> {
    windows().into_iter().filter(|w| !places::system(&quiet::class(*w))).filter_map(|w| {
        let (title, owned) = (title(w), unsafe { GetWindow(w as _, GW_OWNER) as usize } != 0);
        let program = if owned || title == NO_TITLE { String::new() } else { program(w) };
        let rank = fits_app(&title, &program, words)?;
        (!ours(w)).then_some(((owned, rank), w))
    }).min_by_key(|(rank, _)| *rank).map(|(_, w)| w)
}

/// How the answer begins when the user cut a text short.
const PARTLY: &str = "Only a part was typed:";
/// What was typed of a text before the user cut it short, so that it is neither typed twice nor taken for done.
fn cut_short(words: &str, typed: usize, emptied: bool) -> String {
    let words = words.replace("\r\n", "\n");
    if typed == 0 { return format!("Nothing was typed{}: the user talked to you. ", if emptied { ", but the field was emptied" } else { "" }); }
    let tail: String = words.chars().take(typed).skip(typed.saturating_sub(40)).collect();
    format!("{PARTLY} {typed} of {} characters, up to {tail:?}. Then the user talked to you. That part stays there. If the text is still wanted, type only the rest, without replace. ", words.chars().count())
}

/// Extracts the root failure from a controller action response, preferring real errors over trailing `not_run` entries.
fn outcome_error(done: &Value) -> Option<Fault> {
    let results = done["results"].as_array().cloned().unwrap_or_default();
    let result = results.iter().find(|r| {
        let s = r["execution"]["status"].as_str().unwrap_or("unknown");
        s != "dispatched" && s != "not_run"
    }).or_else(|| results.iter().find(|r| r["execution"]["status"] != "dispatched")).or(results.first()).unwrap_or(&Value::Null);
    let status = result["execution"]["status"].as_str().unwrap_or("unknown");
    if status == "dispatched" { return None; }
    let msg = result["error"]["message"].as_str()
        .or_else(|| result["execution"]["reason"].as_str())
        .or_else(|| result["execution"]["detail"].as_str())
        .or_else(|| done["error"]["message"].as_str())
        .unwrap_or("the target ignored or skipped the action");
    let why = format!("{msg} ({status})");
    // Only if none of them ran can it be tried once more: a click must not come twice.
    let none = !results.is_empty() && results.iter().all(|r| matches!(r["execution"]["status"].as_str(), Some("not_run" | "refused")));
    Some(if none { Fault::Refused(why) } else { Fault::Broken(why) })
}

struct Controller { child: Child, line: Line, secrets: PathBuf, hold: Option<fs::File>, job: isize }

/// The bar of Windows with the open programs.
fn taskbar(window: usize) -> bool { ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&quiet::class(window).as_str()) }
/// What the model saw last: which screen, where it lies on the desktop, how much it was shrunk and which window was in front.
struct Seen { screen: usize, x: f64, y: f64, width: f64, height: f64, scale: f64, front: usize, lies: [f64; 4], place: [i32; 4], look: Vec<u8> }

type Answer = Result<Value, Fault>;
/// The window the model works in by itself, while the user goes on with their own mouse and keyboard. `last` is where its
/// mouse is, on the desktop.
struct Work { window: usize, program: String, way: Way, last: Option<(i32, i32)>, /** Whether the text cursor is there: it was clicked, and nothing since could have moved the cursor away. */ cursor: bool, /** What last had the text cursor there, and whether `last` is only a button used by its name, which does not move it. */ focus: usize, by_name: bool, /** The same as focus, in a dialog over the window. */ over: usize, game: bool, /** Whether it looks up the real mouse while it is in front. */ looks: bool }
struct Computer {
    /// Whether the quick ways in Excel were told.
    sheets_told: bool,
    /// Where the click under way was found to be on what it names, so that it is not asked again.
    found: Option<(i32, i32)>,
    
    work: Option<Work>,
    /// How each program takes clicks from behind, as far as that is known.
    ways: BTreeMap<String, Way>,
    /// The cursor that is drawn for it.
    pointer: pointer::Shared,
    /// Tells what watches over the window which one it is, and that it is in use.
    watched: veil::Watched,
    folder: PathBuf,
    controller: Option<Controller>,
    /// The controller while it starts. It takes some seconds, in which the model already looks at the screen.
    starting: Option<JoinHandle<Result<Controller, String>>>,
    seen: Option<Seen>,
    /// The window the model last clicked or typed in. Keys without a window's name go there, if it is still in front.
    used: Option<usize>,
    /// The controller's picture from after the last action.
    state: Option<(Value, Instant)>,
    /// An action that was carried out, while the controller still takes that picture.
    pending: Option<mpsc::Receiver<Answer>>,
    running: Running,
    /// The user pressed Stop, or Codex is gone.
    stopped: Arc<AtomicBool>,
    /// What moves all the time in the window, how often in a row it did not come to rest after an action, and whether the
    /// picture for the last one has to be taken before it did.
    settle: Settle,
    restless: u8,
    moving: bool,
    buttons: Vec<Button>,
    /// Where the last click was, and how many in a row there changed nothing.
    dull: (f64, f64, u8),
    tries: Tries,
    stirs: crate::effect::Stirs,
    /// What is drawn on the user's screen for them.
    marks: draw::Shared,
    /// Whether it goes in circles, and when that was last asked.
    circles: (Circles, SystemTime),
    /// When the model was last told that Tephra's voice has a volume of its own.
    louder: Option<Instant>,
    /// What a call was to type that was turned down because the user spoke. A model took such a call for done and ticked it off.
    missed: Option<Vec<String>>,
    /// The point of a click that was held because something else is there.
    mixed: Option<(i32, i32)>,
    /// When deleting many files was held, and the user is to be asked.
    deleting: Option<SystemTime>,
    /// A button of a page that was pressed last and sends or orders something, and where it is.
    sent: Option<(String, (i32, i32))>,
    /// When and where it did something last, for the edge around the monitor.
    used_at: edge::Shared,
    /// Programs that take the arrows from the real keyboard, and those that do only while they are in front themselves.
    hard: BTreeSet<String>,
    bare: BTreeSet<String>,
    /// Whether the last keys went to the real keyboard.
    pressed: bool,
    /// How many actions of a series were carried out when the user cut it short.
    carried: Option<usize>,
    rounds: Rounds,
    /// Holds the model's mouse still after a move, until the picture is taken.
    resting: Option<quiet::Resting>,
    /// Keeps the model's window from following the user's mouse while the model works in it.
    lingering: Option<quiet::Lingering>,
    /// When the model last got an answer. What the user wrote after that it has not read yet.
    told: SystemTime,
    /// Tick timestamp of Tephra's own last foreground SendInput so yield_to_user ignores it.
    own_input: Option<u32>,
    /// Pending cursor restore `(orig, placed)` after a foreground hover, restored after screenshot.
    restore_cursor: Option<((i32, i32), (i32, i32))>,
    /// Whether the most recent `quietly` batch used foreground SendInput.
    used_front: bool,
    /// Last 960x540 glance shown to the model via `see_own`.
    last_glance: Option<(usize, Vec<u8>)>,
    /// Single pre-action glance shared across rounds, carry_out, and settle.
    pre_glance: Option<(usize, Vec<u8>)>,
    /// Single post-action 960x540 glance captured by see_own and reused across answered, dulled, and rounds.after.
    after: Option<(usize, Vec<u8>)>,
    /// For whose request it works, so that the files it changes can be put back.
    who: Option<keep::Who>,
    /// Looks up and copies the files of the windows, beside the work.
    keeper: Option<keep::Keeper>,
}

/// The controller's job, so that Stop can end it in the middle of an action.
type Running = Arc<Mutex<Option<isize>>>;

fn text(e: impl std::fmt::Display) -> String { e.to_string() }
/// Tells news from the movement that is always there, such as a drifting background or a blinking light. The window is cut
/// into patches, and one counts only if it moves after having been calm. Measured on Balatro: its background makes 0 to 3
/// such patches, and a pack that opens or a hand that is dealt makes 36 to 439.
struct News { wide: usize, last: Vec<u8>, moved: Vec<Option<Instant>> }
impl News {
    const ACROSS: usize = 32;
    const DOWN: usize = 18;
    const CALM: Duration = Duration::from_millis(1500);
    const LITTLE: usize = 3;
    fn new(wide: usize) -> Self { News { wide, last: vec![], moved: vec![None; Self::ACROSS * Self::DOWN] } }
    fn shows(&mut self, now: &[u8], at: Instant) -> bool {
        let high = now.len() / 4 / self.wide;
        let (w, h) = (self.wide / Self::ACROSS, high / Self::DOWN);
        let mut fresh = 0;
        if self.last.len() == now.len() {
            for (n, moved) in self.moved.iter_mut().enumerate() {
                let (left, top) = (n % Self::ACROSS * w, n / Self::ACROSS * h);
                let other = (top..top + h).map(|y| {
                    let row = (y * self.wide + left) * 4..(y * self.wide + left + w) * 4;
                    now[row.clone()].chunks_exact(4).zip(self.last[row].chunks_exact(4)).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 24)).count()
                }).sum::<usize>();
                if other * 25 <= w * h { continue; }
                if moved.is_none_or(|then| at.duration_since(then) >= Self::CALM) { fresh += 1; }
                *moved = Some(at);
            }
        }
        self.last = now.to_vec();
        fresh > Self::LITTLE
    }
}

/// Puts the mouse on a point before it is pressed there. The controller does both in the same instant, and a program that
/// looks at the mouse once per frame then takes the press for the thing the mouse was on before.
fn point_first(actions: &[Value], mouse: (i32, i32)) -> Vec<Value> {
    let mut mouse = Some((mouse.0 as f64, mouse.1 as f64));
    let mut all = vec![];
    for a in actions {
        let spot = |k: &str| a[k]["point"]["x"].as_f64().zip(a[k]["point"]["y"].as_f64());
        if a["action"] == "drag" {
            if spot("from") != mouse { all.push(json!({ "action": "move_pointer", "target": a["from"] })); }
            mouse = spot("to");
        } else if !a["target"]["point"].is_null() { mouse = spot("target"); }
        all.push(a.clone());
    }
    // The controller takes no more than this at once.
    if all.len() > 20 { actions.to_vec() } else { all }
}

/// An action without its words, to tell whether it is the same as another.
fn act(name: &str, a: &Value) -> Act {
    let one = std::slice::from_ref(a);
    let parts = a["steps"].as_array().map_or(one, |l| l);
    let (mut told, mut at) = (name.to_string(), vec![]);
    for p in parts {
        for k in ["do", "name", "keys", "text", "direction", "button"] { if let Some(w) = p[k].as_str() { told += &format!(" {w}"); } }
        for (x, y) in [("x", "y"), ("to_x", "to_y")] { at.extend(p[x].as_f64().zip(p[y].as_f64())); }
    }
    Act { name: told, at }
}

/// Sees when the mouse button has been let go, which is when a click is over. The controller tells only much later.
struct Release { down: bool, ups: usize, last: Option<Instant> }
impl Release {
    fn new() -> Self { Release { down: false, ups: 0, last: None } }
    fn look(&mut self) {
        let down = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(*k as i32) } < 0);
        if self.down && !down { self.ups += 1; self.last = Some(Instant::now()); }
        self.down = down;
    }
    /// When an action with so many clicks ended. `meant` is when it should have, which counts if the clicks are never seen.
    fn end(&self, clicks: usize, meant: Instant) -> Instant {
        const LATE: Duration = Duration::from_millis(800);
        match self.last {
            _ if clicks == 0 => meant,
            Some(at) if self.ups >= clicks => at,
            _ => meant + LATE,
        }
    }
}

/// Names the steps that were left out. Models took a click that was skipped for one that was made.
fn not_done(steps: &[Value]) -> String {
    let name = |a: &Value| {
        let word = |k: &str| a[k].as_str().filter(|s| !s.is_empty());
        let action = word("do").unwrap_or("step");
        match word("what").or(word("keys")).or(word("text")) { Some(on) => format!("{action} {}", on.chars().take(40).collect::<String>()), None => action.to_string() }
    };
    if steps.is_empty() { String::new() } else { format!("Not done: {}. ", steps.iter().map(name).collect::<Vec<_>>().join(", ")) }
}
pub fn front() -> usize { unsafe { GetForegroundWindow() as usize } }
const OFF: &str = "Nothing was done: Use this PC is off in Tephra. The user can turn it on with Ctrl+U.";
const FETCHED: &str = "Nothing was typed yet: that window was behind another and has now come to the front. ";
/// Where a window lies in its picture, which is always 1600 x 900, or 900 x 1600 for one that stands upright. The window is in
/// the middle and as large as fits. A model keeps using points it remembers, and so most of them stay right when the user
/// makes the window larger or smaller. `x` and `y` are where the picture begins on the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame { wide: u32, high: u32, x: f64, y: f64, scale: f64 }
impl Frame {
    fn around([left, top, wide, high]: [i32; 4]) -> Self {
        let (w, h) = if high > wide { (900, 1600) } else { (1600, 900) };
        let scale = (wide as f64 / w as f64).max(high as f64 / h as f64).max(0.01);
        Frame { wide: w, high: h, scale, x: left as f64 - (w as f64 * scale - wide as f64) / 2.0, y: top as f64 - (h as f64 * scale - high as f64) / 2.0 }
    }
}
const RESIZED: &str = "Nothing was done yet: the window was moved or has another size since your last picture, so its points no longer fit. Use the points of this picture. ";
#[link(name = "kernel32")]
extern "system" { fn GetTickCount() -> u32; }
/// How long after the user's own mouse or keyboard input in the model's window Tephra pauses before acting.
const USER_IDLE_MS: u32 = 1200;
/// How long global input must be idle before Tephra uses direct foreground SendInput in the active window.
const FRONT_MOUSE_IDLE_MS: u32 = 500;
fn idle_since(now_tick: u32, last_tick: u32, own: Option<u32>) -> u32 {
    if own == Some(last_tick) { u32::MAX } else { now_tick.wrapping_sub(last_tick) }
}
pub fn user_idle_ms(own: Option<u32>) -> u32 {
    let Some(last) = quiet::last_input_time() else { return u32::MAX };
    idle_since(unsafe { GetTickCount() }, last, own)
}
fn user_active(is_front: bool, p: (i32, i32), r: [i32; 4], idle_ms: u32) -> bool {
    is_front && idle_ms < USER_IDLE_MS && p.0 >= r[0] && p.1 >= r[1] && p.0 < r[0] + r[2] && p.1 < r[1] + r[3]
}
fn user_using(window: usize, own: Option<u32>) -> bool {
    if front() != window { return false; }
    let mut p = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut p) == 0 } { return false; }
    user_active(true, (p.x, p.y), place(window), user_idle_ms(own))
}
/// How long the user's hands have to rest before their window gives up the front for a click of the model.
const RESTS: u32 = 300;
fn can_front_mouse(share: bool, window: usize, pt: (i32, i32), own: Option<u32>) -> bool {
    share && front() == window
        && user_idle_ms(own) >= FRONT_MOUSE_IDLE_MS
        && quiet::class(under(window, pt)) != "#32768"
        && owner(root(pt.0, pt.1)) == owner(window)
        && (crate::admin::is_admin() || !crate::admin::runs_as_admin(owner(window)))
}
/// Whether the user holds a window by its title bar or its edge.
fn dragged(window: usize) -> bool {
    unsafe {
        let mut about: GUITHREADINFO = std::mem::zeroed();
        about.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        let thread = GetWindowThreadProcessId(window as _, std::ptr::null_mut());
        thread != 0 && GetGUIThreadInfo(thread, &mut about) != 0 && about.flags & GUI_INMOVESIZE != 0
    }
}
const USERS: &str = "Nothing was done: the taskbar, the Start menu, the desktop and the keys for them belong to the user. The tool window opens a program, moves its window and sizes it.";
const TAKEN: &str = "Nothing was done yet. Do it again with the points of this picture. ";
/// What an action is aimed at: a point in the last picture, a window by its title, or the window in front.
#[derive(Debug, PartialEq)]
enum Aim<'a> { At(&'a Value), Named(String), Front }
fn aim<'a>(name: &str, a: &'a Value) -> Option<Aim<'a>> {
    match name {
        "click" | "move" | "drag" | "scroll" => Some(Aim::At(a)),
        "type" | "press" => Some(match a["window"].as_str().unwrap_or_default().trim() { "" => Aim::Front, words => Aim::Named(words.to_lowercase()) }),
        "wait_and_press" => Some(Aim::Front),
        "steps" => { let first = a["steps"].get(0)?; aim(first["do"].as_str().filter(|d| *d != "steps")?, first) }
        _ => None,
    }
}
/// Whether an action may write something, and the buttons and keys in it whose work cannot be taken back.
fn did(name: &str, a: &Value) -> (bool, Vec<String>) {
    let words = |k: &str| a[k].as_str().unwrap_or_default();
    let what = |w: &str, or: &str| vec![if w.is_empty() { or } else { w }.chars().take(60).collect::<String>()];
    match name {
        "steps" => a["steps"].as_array().into_iter().flatten().fold((false, vec![]), |(wrote, mut gone), s| { let (w, g) = did(s["do"].as_str().filter(|d| *d != "steps").unwrap_or_default(), s); gone.extend(g); (wrote || w, gone) }),
        "click" => (false, if draw::risky(words("what")) { what(words("what"), "") } else { vec![] }),
        "press" => { let k = keys(a).join("+"); let risky = draw::risky_keys(&k, words("what")); (true, if risky { what(words("what"), &k) } else { vec![] }) }
        "use_control" | "use" => (a["value"].is_string() || a["text"].is_string(), if a["value"].is_null() && a["text"].is_null() && draw::risky(words("name")) { what(words("name"), "") } else { vec![] }),
        "type" => (true, vec![]),
        _ => (false, vec![]),
    }
}
/// What of an action cannot be taken back and was really carried out, by what the action says of itself. A batch may have stopped in the
/// middle, and where it is not known whether a step still went, that is said.
fn went(name: &str, a: &Value, done: &Result<Value, String>) -> Vec<String> {
    const HELD: [&str; 7] = ["It was not clicked", "The key was not pressed", "was not used", "Nothing was", "NOT CARRIED OUT", "There is nothing called", "things fit \""];
    let held = |s: &str| HELD.iter().any(|h| s.contains(h));
    let perhaps = |gone: Vec<String>| gone.into_iter().map(|g| format!("{g} (perhaps)")).collect::<Vec<_>>();
    let said: &str = match done { Ok(d) => d[1]["text"].as_str().unwrap_or_default(), Err(e) => e };
    if name != "steps" { let gone = did(name, a).1; return if held(said) { vec![] } else if done.is_ok() { gone } else { perhaps(gone) }; }
    let list = a["steps"].as_array().map_or(&[][..], |l| l);
    let of = |s: &Value| did(s["do"].as_str().filter(|d| *d != "steps").unwrap_or_default(), s).1;
    // A batch that ended in an error does not say how far it came.
    if done.is_err() { return if held(said) { vec![] } else { perhaps(list.iter().flat_map(of).collect()) }; }
    if said.contains(&format!("All {} steps done", list.len())) { return list.iter().flat_map(of).collect(); }
    let end = format!(" of {} steps, then stopped", list.len());
    let Some((before, after)) = said.split_once(&end) else { return vec![] };
    let n = before.rsplit(' ').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0).min(list.len());
    // The steps that were not done are listed at the end of it. The ones between them and the last one done are not certain.
    let not = (n..list.len()).find(|at| after.contains(&not_done(&list[*at..]))).unwrap_or(list.len());
    let unsure = if held(after) { n } else { not };
    list[..n].iter().flat_map(of).chain(perhaps(list[n..unsure].iter().flat_map(of).collect())).collect()
}
/// The files whose whole path an action types, and the names without a folder that it types where a name for a file is asked for.
fn typed(name: &str, a: &Value, asked: impl Fn() -> bool) -> (Vec<PathBuf>, Vec<String>) {
    let text = |a: &Value| a["text"].as_str().or(a["value"].as_str()).unwrap_or_default().to_string();
    let field = |a: &Value| ["name", "what"].iter().any(|k| a[*k].as_str().is_some_and(|n| n.to_lowercase().contains("file name")));
    let steps = if name == "steps" { a["steps"].as_array().map_or(&[][..], |l| l) } else { std::slice::from_ref(a) };
    let (mut files, mut names, mut asked_for) = (vec![], vec![], false);
    for s in steps {
        if s["do"] == "press" && asks(&keys(s)) && keys(s).last().is_some_and(|k| k != "p") { asked_for = true; }
        let said = text(s);
        let said = said.trim().trim_matches('"');
        if said.is_empty() { continue; }
        files.extend(keep::paths_in(said));
        let bare = said.len() < 200 && !said.contains(['\\', '/', ':', '\n', '*', '?', '"', '<', '>', '|']);
        // Other windows ask for text as well, such as the one for finding, so there it has to look like a file.
        let ending = || Path::new(said).extension().and_then(|e| e.to_str()).is_some_and(|e| e.len() < 6 && e.chars().any(|c| c.is_ascii_alphabetic()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
        if bare && (asked_for || field(s) || ending() && asked()) { names.push(said.to_string()); }
    }
    (files, names)
}
/// The whole window at a point of the desktop.
pub fn root(x: i32, y: i32) -> usize { unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) as usize } }
/// The open windows a user can see or has minimized, the front one first.
pub fn windows() -> Vec<usize> {
    unsafe extern "system" fn note(window: HWND, list: LPARAM) -> i32 {
        // SAFETY: `list` is the vector below, which outlives the call that lists the windows.
        let list = unsafe { &mut *(list as *mut Vec<usize>) };
        if unsafe { IsWindowVisible(window) } != 0 { list.push(window as usize); }
        1
    }
    let mut list: Vec<usize> = vec![];
    unsafe { EnumWindows(Some(note), &mut list as *mut _ as LPARAM); }
    list
}
fn minimized(window: usize) -> bool { unsafe { IsIconic(window as _) != 0 } }
/// The open window with these words in its title, in small letters.
fn named(words: &str) -> Option<usize> { windows().into_iter().find(|w| title(*w).to_lowercase().contains(words)) }
/// Whether a window was opened by another one, or by one that was, such as the question whether to replace a file.
fn belongs(window: usize, to: usize) -> bool {
    let mut w = window;
    for _ in 0..6 { w = unsafe { GetWindow(w as _, GW_OWNER) as usize }; if w == to { return true; } if w == 0 { return false; } }
    false
}
/// Office gives its dialogs, such as Create Table, to a window of its own that is never seen. Such a dialog lies over the first
/// window behind it that stands by itself.
fn astray(window: usize, to: usize, all: &[usize]) -> bool {
    let (above, thread) = (|w: usize| unsafe { GetWindow(w as _, GW_OWNER) as usize }, |w: usize| unsafe { GetWindowThreadProcessId(w as _, std::ptr::null_mut()) });
    let mut w = above(window);
    if w == 0 || thread(window) != thread(to) || unsafe { GetWindowLongPtrW(window as _, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT != 0 { return false; }
    for _ in 0..6 { if w == 0 { break; } if unsafe { IsWindowVisible(w as _) } != 0 { return false; } w = above(w); }
    all.iter().skip_while(|w| **w != window).find(|w| **w != window && above(**w) == 0 && thread(**w) == thread(to) && !minimized(**w)) == Some(&to)
}
/// On which screen a window is, if that is not the main one.
fn elsewhere(r: [i32; 4], all: &[[i32; 4]]) -> Option<usize> {
    let (x, y) = (r[0] + r[2] / 2, r[1] + r[3] / 2);
    all.iter().position(|s| x >= s[0] && x < s[0] + s[2] && y >= s[1] && y < s[1] + s[3]).filter(|n| *n > 0).map(|n| n + 1)
}
/// The titles of the open windows, for a model that looks for one.
fn open_ones() -> String { windows().into_iter().filter(|w| !minimized(*w)).map(title).filter(|t| t != "(no title)").take(20).collect::<Vec<_>>().join("; ") }
/// The menus, lists and messages that belong to a window and lie over it, the front one first. Windows makes each a window of
/// its own.
fn popups(window: usize) -> Vec<usize> {
    let (id, [left, top, wide, high]) = (owner(window), place(window));
    let all = windows();
    all.iter().copied().filter(|w| *w != window && owner(*w) == id && !minimized(*w)
        && (belongs(*w, window) || quiet::class(*w) == "#32768" || astray(*w, window, &all))
        && { let r = place(*w); r[2] > 4 && r[3] > 4 && (r[0] < left + wide && r[1] < top + high && r[0] + r[2] > left && r[1] + r[3] > top || fetched(*w, [left, top, wide, high])) }).collect()
}
/// Brings a dialog that opened elsewhere, such as on another monitor, over the window it belongs to. Nobody saw it there, and what was meant
/// for it was typed into the document. Only dialogs: a palette may lie where the user has put it.
fn fetched(dialog: usize, over: [i32; 4]) -> bool {
    if !["#32770", "bosa_sdm_msword", "NUIDialog"].contains(&quiet::class(dialog).as_str()) && !quiet::class(dialog).starts_with("bosa_sdm_") || over[0] < -30000 { return false; }
    let r = place(dialog);
    let (x, y) = (over[0] + (over[2] - r[2]).max(0) / 2, over[1] + (over[3] - r[3]).max(0) / 3);
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    unsafe { SetWindowPos(dialog as _, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) != 0 }
}
/// Whether a shortcut is meant for the whole program, such as ctrl+s, and not for the text where the cursor is, such as ctrl+v.
fn whole(keys: &Value) -> bool {
    let k: Vec<&str> = keys.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    k.iter().any(|k| ["ctrl", "control"].contains(k)) && k.last().is_some_and(|l| l.len() == 1 && !["a", "c", "v", "x", "y", "z"].contains(l))
}
/// The window that gets the keys: a dialog that lies over the model's window and is in use, or that window itself.
fn keyed(window: usize) -> usize {
    let over = popups(window);
    let active = quiet::active(window);
    if active == window { return window; }
    if over.contains(&active) { return active; }
    // A program behind another one has no window in use. The dialog in front of its others is where it goes on.
    let style = |w: usize, which| unsafe { GetWindowLongPtrW(w as _, which) } as u32;
    over.into_iter().find(|w| style(*w, GWL_STYLE) & WS_CAPTION == WS_CAPTION && style(*w, GWL_EXSTYLE) & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) == 0).unwrap_or(window)
}
/// The dialog over a window that has to be answered before what is below it, or 0. Lists and menus that open at a field are none.
fn dialog(window: usize) -> usize {
    let over = keyed(window);
    if over != window && unsafe { GetWindowLongPtrW(over as _, GWL_STYLE) } as u32 & WS_CAPTION == WS_CAPTION { over } else { 0 }
}
/// Whether the dialog now over a window is one that nobody could expect: neither the one before, nor opened by keys that do so.
fn unforeseen(was: usize, now: usize, opened: bool, later: bool) -> bool { now != 0 && now != was && !opened && !later }
/// Whether a step may answer a dialog, so that it goes.
fn closes(a: &Value) -> bool {
    match a["do"].as_str() { Some("use" | "click") => true, Some("press") => matches!(keys(a).as_slice(), [k] if ["enter", "return", "esc", "escape"].contains(&k.as_str())), _ => false }
}
/// Whether a good part of a dialog lies outside the window it belongs to, and so outside its picture.
fn cut_off(dialog: [i32; 4], window: [i32; 4]) -> bool {
    let along = |n: usize| ((dialog[n] + dialog[n + 2]).min(window[n] + window[n + 2]) - dialog[n].max(window[n])).max(0) as i64;
    along(0) * along(1) * 10 < dialog[2] as i64 * dialog[3] as i64 * 9
}
/// The last step of a batch if it is a stroke, also with a save after it.
fn stroke_of(list: &[Value]) -> Option<&Value> {
    list.iter().rev().find(|s| s["do"] != "press" || !whole(&json!(keys(s)))).filter(|s| s["do"] == "drag")
}
/// What a window shows, with what lies over it.
fn shown(window: usize) -> Result<(Vec<u8>, i32, i32), String> {
    let (mut all, wide, high) = quiet::picture(window)?;
    let [left, top, ..] = place(window);
    for p in popups(window).into_iter().rev() {
        let (Ok((small, w, h)), [x, y, ..]) = (quiet::picture(p), place(p)) else { continue };
        for j in 0..h { for i in 0..w {
            let (to_x, to_y) = (x - left + i, y - top + j);
            if to_x < 0 || to_y < 0 || to_x >= wide || to_y >= high { continue; }
            let (from, to) = (((j * w + i) * 4) as usize, ((to_y * wide + to_x) * 4) as usize);
            all[to..to + 4].copy_from_slice(&small[from..from + 4]);
        } }
    }
    Ok((all, wide, high))
}
/// The window that takes the mouse at a point: one that lies over the model's window, or that itself.
fn under(window: usize, (x, y): (i32, i32)) -> usize {
    popups(window).into_iter().find(|w| { let r = place(*w); x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3] }).unwrap_or(window)
}
/// The keys of a press, such as ctrl+s.
/// Whether keys may take the cursor to another field or window.
fn leaves(keys: &[String]) -> bool { opens(keys) || matches!(keys, [k] if ["tab", "enter", "return", "esc", "escape"].contains(&k.as_str())) || keys.iter().any(|k| k == "tab") }
/// What was typed since the last button, if the last step presses one or sends.
fn to_send(steps: &[Value]) -> Vec<String> {
    let Some((last, before)) = steps.split_last() else { return vec![] };
    let button = |a: &Value| a["do"] == "use" && a["text"].as_str().or(a["value"].as_str()).is_none() || a["do"] == "click" && draw::risky(a["what"].as_str().unwrap_or_default());
    if !button(last) { return vec![]; }
    let from = before.iter().rposition(|a| button(a) || a["do"] == "press" && closes(a)).map_or(0, |n| n + 1);
    before[from..].iter().filter(|a| a["do"] == "type").filter_map(|a| a["text"].as_str()).map(String::from).collect()
}
/// The words of a name or a description that say something, without those that only name its kind.
fn telling(s: &str) -> Vec<String> {
    const KIND: [&str; 22] = ["the", "a", "an", "of", "to", "in", "on", "for", "and", "button", "field", "box", "link", "icon", "tab", "menu", "item", "option", "entry", "list", "dropdown", "checkbox"];
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).filter(|w| !KIND.contains(&w.as_str())).collect()
}
/// Whether what a click is said to be for and what is there can be the same. One word in common is enough.
fn related(what: &str, there: &str) -> bool {
    let (a, b) = (telling(what), telling(there));
    a.is_empty() || b.is_empty() || a.iter().any(|w| b.iter().any(|v| v == w || w.len() > 3 && (v.starts_with(w.as_str()) || w.starts_with(v.as_str()) && v.len() > 3)))
}
/// The one control whose whole name stands in what a click is said to be for, if it is the only one and not at the point.
fn intended(what: &str, list: &[ask::Control], at: (i32, i32)) -> Option<usize> {
    let says = telling(what);
    let fits: Vec<usize> = (0..list.len()).filter(|n| { let name = telling(&list[*n].name); !name.is_empty() && name.len() <= says.len() && says.windows(name.len()).any(|w| w == name) }).collect();
    let most = fits.iter().map(|n| telling(&list[*n].name).len()).max()?;
    let mut best = fits.into_iter().filter(|n| telling(&list[*n].name).len() == most);
    let one = best.next()?;
    let c = &list[one];
    let here = (c.at.0 - at.0).abs() * 2 <= c.size.0 && (c.at.1 - at.1).abs() * 2 <= c.size.1;
    (best.next().is_none() && !here && !c.off).then_some(one)
}
/// Whether a click would reach something else than the control of this name. Its own text or picture lies inside it.
fn covers(reached: &[String], name: &str) -> bool {
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let name = bare(name);
    !name.is_empty() && !reached.iter().any(|n| bare(n).contains(&name))
}
/// Whether it is a sheet of LibreOffice.
fn calc(window: usize) -> bool { quiet::class(window) == "SALFRAME" && title(window).contains("Calc") }
/// What a call types, in its order.
fn types(name: &str, a: &Value) -> Vec<String> {
    let steps = if name == "steps" { a["steps"].as_array().map_or(&[][..], |l| l) } else { std::slice::from_ref(a) };
    steps.iter().filter_map(|s| s["text"].as_str().or(s["value"].as_str())).filter(|s| !s.trim().is_empty()).map(|s| s.chars().take(60).collect()).collect()
}
/// The first of these texts that no field holds. Only letters and digits count, as a field may write 1200 as 1,200.
fn absent(texts: &[String], fields: &[Option<String>]) -> Option<String> {
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    // A field that does not tell, such as one for a password, may hold any of them.
    if fields.is_empty() || fields.iter().any(Option::is_none) { return None; }
    let held: Vec<String> = fields.iter().flatten().map(|f| bare(f)).collect();
    texts.iter().find(|t| { let t = bare(t); !t.is_empty() && !held.iter().any(|h| h.contains(&t)) }).map(|t| t.chars().take(60).collect())
}
/// Whether keys ask for a window with a name to type, for saving, opening or printing. What is typed next is meant for that window alone.
fn asks(keys: &[String]) -> bool {
    let ctrl = keys.iter().any(|k| ["ctrl", "control"].contains(&k.as_str()));
    keys.last().is_some_and(|l| l == "f12" || ctrl && ["s", "o", "p"].contains(&l.as_str()))
}
/// Whether keys open a window for words in an Office program, such as Find and Replace. In a browser the same keys open no window.
fn finds(keys: &[String], class: &str) -> bool {
    let [ctrl, last] = keys else { return false };
    ["ctrl", "control"].contains(&ctrl.as_str()) && match class { "OpusApp" => ["h", "g"].contains(&last.as_str()), "XLMAIN" => ["h", "g", "f"].contains(&last.as_str()), "PPTFrameClass" => ["h", "f"].contains(&last.as_str()), _ => false }
}
/// Office stays open without a file, as a grey window that the user still sees after "close it".
fn emptied(title: &str) -> &'static str {
    if ["Excel", "Word", "PowerPoint"].contains(&title) { "No file is open in this window any more: it stays as an empty, grey one. If the user wanted it closed, press alt+f4 too. " } else { "" }
}
/// Whether a click is meant for something that is on or off.
fn for_a_switch(what: &str) -> bool { let w = what.to_lowercase(); ["switch", "toggle", "checkbox", "check box", "tick box"].iter().any(|k| w.contains(k)) }
/// Whether keys may open a window, such as the one for saving.
fn opens(keys: &[String]) -> bool {
    const WRITING: [&str; 18] = ["a", "b", "c", "i", "u", "v", "x", "y", "z", "left", "right", "up", "down", "home", "end", "backspace", "delete", "space"];
    let Some(last) = keys.last() else { return false };
    let function = last.len() > 1 && last.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok());
    function || keys.iter().any(|k| ["win", "windows", "cmd", "meta", "super"].contains(&k.as_str())) || keys.iter().any(|k| ["ctrl", "control", "alt"].contains(&k.as_str())) && !WRITING.contains(&last.as_str())
}
fn keys(a: &Value) -> Vec<String> {
    quiet::keys_in(a["keys"].as_str().unwrap_or_default())
}
/// What a step wants of the sound of this PC. That goes to Windows, so the window it names, if any, does not matter.
fn sound_of(step: &Value) -> Option<sound::Wish> { (step["do"] == "press").then(|| sound::wish(step["keys"].as_str().unwrap_or_default()))? }
/// The same for a whole call, if it wants nothing else.
fn sounds(name: &str, a: &Value) -> Option<Vec<sound::Wish>> {
    match name {
        "press" => Some(vec![sound::wish(a["keys"].as_str()?)?]),
        "steps" => a["steps"].as_array().filter(|l| !l.is_empty() && l.len() <= STEPS)?.iter().map(sound_of).collect(),
        _ => None,
    }
}
/// Brings a window to the front, out of the taskbar if it is minimized.
fn bring(window: usize) -> bool {
    unsafe {
        if minimized(window) { ShowWindowAsync(window as _, SW_RESTORE); }
        // Windows lets only the program that had the last input change the window in front. An empty movement is one.
        let nudge = INPUT { r#type: INPUT_MOUSE, Anonymous: std::mem::zeroed() };
        SendInput(1, &nudge, std::mem::size_of::<INPUT>() as i32);
        SetForegroundWindow(window as _);
    }
    for _ in 0..20 {
        if front() == window && !minimized(window) { sleep(Duration::from_millis(250)); return true; }
        sleep(Duration::from_millis(50));
    }
    false
}

pub const NO_TITLE: &str = "(no title)";
pub fn title(window: usize) -> String {
    let mut name = [0u16; 512];
    let n = unsafe { GetWindowTextW(window as _, name.as_mut_ptr(), name.len() as i32) };
    let name = String::from_utf16_lossy(&name[..n.max(0) as usize]);
    if name.trim().is_empty() { NO_TITLE.into() } else { name }
}
/// True if the window belongs to Tephra: either the program that started this one or another copy of it.
fn ours(window: usize) -> bool {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window as _, &mut id) };
    let system = sysinfo::System::new_with_specifics(sysinfo::RefreshKind::nothing().with_processes(sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always)));
    let exe = system.process(sysinfo::Pid::from_u32(id)).and_then(|p| p.exe().map(Path::to_path_buf));
    exe.is_some() && exe == std::env::current_exe().ok()
}
/// Ends the action under way, and lets go of any key or mouse button it still held.
fn halt(running: &Running) {
    let Some(job) = running.lock().unwrap().take() else { return };
    unsafe {
        TerminateJobObject(job as HANDLE, 1);
        sleep(Duration::from_millis(100));
        let mut up: Vec<INPUT> = Vec::new();
        for key in [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN].into_iter().filter(|k| GetAsyncKeyState(*k as i32) < 0) {
            let mut i: INPUT = std::mem::zeroed();
            i.r#type = INPUT_KEYBOARD;
            i.Anonymous.ki.wVk = key;
            i.Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
            up.push(i);
        }
        if GetAsyncKeyState(VK_LBUTTON as i32) < 0 {
            let mut i: INPUT = std::mem::zeroed();
            i.r#type = INPUT_MOUSE;
            i.Anonymous.mi.dwFlags = MOUSEEVENTF_LEFTUP;
            up.push(i);
        }
        if !up.is_empty() { SendInput(up.len() as u32, up.as_ptr(), std::mem::size_of::<INPUT>() as i32); }
    }
}

/// Windows ends every program in this job when the bridge ends, however it ends.
/// The controller is two programs, one started by the other, so it is always ended through the job.
fn tie_to_us(child: &Child) -> Result<isize, String> {
    use std::os::windows::io::AsRawHandle;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of_val(&limits) as u32;
        if job.is_null() || SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as _, size) == 0
            || AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) == 0 {
            return Err(text(std::io::Error::last_os_error()));
        }
        Ok(job as isize)
    }
}

impl Controller {
    /// Listens on this PC only, with a certificate and a token made for this one run.
    fn start(folder: &Path) -> Result<Self, String> {
        let made = rcgen::generate_simple_self_signed(["localhost".into(), "127.0.0.1".into()]).map_err(text)?;
        let token: String = {
            use sha2::Digest;
            sha2::Sha256::digest(rcgen::KeyPair::generate().map_err(text)?.serialize_der()).iter().map(|b| format!("{b:02x}")).collect()
        };
        // Folders of runs that were cut off. One that is still in use holds its token open, so it stays.
        for old in fs::read_dir(folder).map_err(text)?.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("run-")) {
            let _ = fs::remove_dir_all(old.path());
        }
        let secrets = folder.join(format!("run-{}", std::process::id()));
        fs::create_dir_all(&secrets).map_err(text)?;
        let file = |name: &str, body: &str| { let p = secrets.join(name); fs::write(&p, body).map(|_| p).map_err(text) };
        let (cert, key, pass) = (file("cert.pem", &made.cert.pem())?, file("key.pem", &made.signing_key.serialize_pem())?, file("token", &token)?);
        let hold = {
            use std::os::windows::fs::OpenOptionsExt;
            const READ_ONLY: u32 = 1;
            fs::OpenOptions::new().read(true).share_mode(READ_ONLY).open(&pass).map_err(text)?
        };
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(text)?.port();
        let mut cmd = Command::new(folder.join(PROGRAM));
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let child = cmd.env("NOCA_SERVICE_AUTH_TOKEN_FILE", pass).env("NOCA_SERVICE_TLS_CERT_FILE", &cert).env("NOCA_SERVICE_TLS_KEY_FILE", &key)
            .env("NOCA_SERVICE_AUTH_PUBLIC_DOCS", "false").env("COMPUTER_INTERACTION_HOST", "127.0.0.1").env("COMPUTER_INTERACTION_PORT", port.to_string())
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("computer control could not start: {e}"))?;
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::Specific(Arc::new(vec![Certificate::from_der(made.cert.der()).to_owned()]))).build();
        let agent = ureq::Agent::config_builder().tls_config(tls).http_status_as_error(false).proxy(None).timeout_global(Some(Duration::from_secs(130))).build().into();
        let line = Line { agent, base: format!("https://127.0.0.1:{port}"), token, desktop: String::new() };
        let mut it = Controller { child, line, secrets, hold: Some(hold), job: 0 };
        let ready = tie_to_us(&it.child).and_then(|job| { it.job = job; it.wait() });
        // It has read these by now. The token it reads again for every request.
        let _ = fs::remove_file(&key).and_then(|_| fs::remove_file(&cert));
        if ready.is_err() { it.stop(); }
        ready.map(|_| it)
    }
    fn wait(&mut self) -> Result<(), String> {
        let began = Instant::now();
        loop {
            if self.line.call("/health/ready", None).is_ok() {
                let roots = self.line.call("/accessibility/roots?limit=200", None)?;
                let desktop = roots["roots"].as_array().into_iter().flatten().find(|r| r["kind"] == "desktop" && r["capabilities"].as_array().is_some_and(|c| c.iter().any(|c| c == "visual_action")));
                self.line.desktop = desktop.and_then(|r| r["root_id"].as_str()).ok_or("computer control did not find the desktop")?.into();
                return Ok(());
            }
            if let Some(code) = self.child.try_wait().map_err(text)? { return Err(format!("computer control stopped while starting ({code})")); }
            if began.elapsed() > Duration::from_secs(40) { return Err("computer control did not start in time".into()); }
            sleep(Duration::from_millis(300));
        }
    }
    fn stop(&mut self) {
        if self.job != 0 { unsafe { TerminateJobObject(self.job as HANDLE, 1); CloseHandle(self.job as HANDLE); } self.job = 0; }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.hold = None;
        let _ = fs::remove_dir_all(&self.secrets);
    }
}

impl Line {
    fn call(&self, path: &str, body: Option<&Value>) -> Answer {
        let broken = |e: ureq::Error| Fault::Broken(text(e));
        let (url, pass) = (format!("{}{path}", self.base), format!("Bearer {}", self.token));
        let mut answer = match body {
            Some(b) => self.agent.post(&url).header("Authorization", &pass).header("Content-Type", "application/json").send(b.to_string()),
            None => self.agent.get(&url).header("Authorization", &pass).call(),
        }.map_err(broken)?;
        let bytes = answer.body_mut().with_config().limit(100 << 20).read_to_vec().map_err(broken)?;
        let mut said: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        if answer.status().is_success() { return Ok(said["data"].take()); }
        let why = said["error"]["message"].as_str().map_or_else(|| format!("computer control answered {}", answer.status()), String::from);
        Err(if answer.status().is_client_error() { Fault::Refused(why) } else { Fault::Broken(why) })
    }
    /// A new picture of the whole desktop, by its id. One of a single screen will not do: with more than one, the
    /// controller then refuses every click because the sizes differ. JPEG takes it less than half as long as PNG.
    fn picture(&self) -> Answer {
        self.call(&format!("/screenshot/?media_type=image/jpeg&root_id={}", self.desktop), None).map(|mut d| d["state"]["header"]["state_id"].take())
    }
}

/// Every screen as left, top, width and height on the desktop, the main one first.
pub fn screens() -> Vec<[i32; 4]> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        let mut about: MONITORINFO = std::mem::zeroed();
        about.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut about) != 0 {
            let r = about.rcMonitor;
            (*(list as *mut Vec<(bool, [i32; 4])>)).push((about.dwFlags & MONITORINFOF_PRIMARY == 0, [r.left, r.top, r.right - r.left, r.bottom - r.top]));
        }
        1
    }
    let mut list: Vec<(bool, [i32; 4])> = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &mut list as *mut _ as LPARAM); }
    list.sort_by_key(|s| s.0);
    list.into_iter().map(|s| s.1).collect()
}

/// What one screen shows now, with the mouse, that many times smaller. The controller could do this too, but takes far longer.
fn photograph([left, top, wide, high]: [i32; 4], scale: f64) -> Result<image::RgbImage, String> {
    let size = |n: i32| (n as f64 / scale).round() as i32;
    let (width, height) = (size(wide), size(high));
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let done = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let (dc, bitmap) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, width, height));
        let before = SelectObject(dc, bitmap);
        // Averages the pixels it puts together, so small text stays readable.
        SetStretchBltMode(dc, HALFTONE);
        let copied = StretchBlt(dc, 0, 0, width, height, screen, left, top, wide, high, SRCCOPY | CAPTUREBLT) != 0;
        let mut mouse: CURSORINFO = std::mem::zeroed();
        mouse.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
        if GetCursorInfo(&mut mouse) != 0 && mouse.flags & CURSOR_SHOWING != 0 {
            let mut icon: ICONINFO = std::mem::zeroed();
            if GetIconInfo(mouse.hCursor, &mut icon) != 0 {
                let mut shape: BITMAP = std::mem::zeroed();
                GetObjectW(icon.hbmMask, std::mem::size_of::<BITMAP>() as i32, &mut shape as *mut _ as _);
                let side = size(shape.bmWidth).max(1);
                DrawIconEx(dc, size(mouse.ptScreenPos.x - left - icon.xHotspot as i32), size(mouse.ptScreenPos.y - top - icon.yHotspot as i32), mouse.hCursor, side, side, 0, std::ptr::null_mut(), DI_NORMAL);
                DeleteObject(icon.hbmMask);
                DeleteObject(icon.hbmColor);
            }
        }
        SelectObject(dc, before);
        let mut form: BITMAPINFO = std::mem::zeroed();
        form.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let lines = GetDIBits(dc, bitmap, 0, height as u32, pixels.as_mut_ptr() as _, &mut form, DIB_RGB_COLORS);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
        copied && lines == height
    };
    if !done { return Err("Windows did not give a picture of the screen.".into()); }
    let rgb = pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    image::RgbImage::from_raw(width as u32, height as u32, rgb).ok_or("the picture has the wrong size".into())
}

/// The window in front and a small copy of what it shows, without the mouse.
fn glance() -> (usize, Vec<u8>) {
    let window = front();
    (window, copy(place(window), 960, 540))
}
fn place(window: usize) -> [i32; 4] {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(window as _, &mut r); }
    [r.left, r.top, (r.right - r.left).max(1), (r.bottom - r.top).max(1)]
}
/// A part of the desktop in another size, or in its own, which keeps every pixel as it is.
pub fn copy([left, top, from_wide, from_high]: [i32; 4], wide: i32, high: i32) -> Vec<u8> {
    let mut pixels = vec![0u8; (wide * high * 4) as usize];
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let (dc, bitmap) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, wide, high));
        let before = SelectObject(dc, bitmap);
        SetStretchBltMode(dc, COLORONCOLOR);
        StretchBlt(dc, 0, 0, wide, high, screen, left, top, from_wide, from_high, SRCCOPY);
        SelectObject(dc, before);
        let mut form: BITMAPINFO = std::mem::zeroed();
        form.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        GetDIBits(dc, bitmap, 0, high as u32, pixels.as_mut_ptr() as _, &mut form, DIB_RGB_COLORS);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
    pixels
}
pub fn owner(window: usize) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window as _, &mut id) };
    id
}

/// The file name of the program a window belongs to. It stays the same when the program is started again.
pub fn program(window: usize) -> String { path_of(window).rsplit('\\').next().unwrap_or_default().to_lowercase() }
pub fn path_of(window: usize) -> String {
    let mut path = [0u16; 1024];
    let mut size = path.len() as u32;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, owner(window));
        if handle.is_null() { return String::new(); }
        if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut size) == 0 { size = 0; }
        CloseHandle(handle);
    }
    String::from_utf16_lossy(&path[..size as usize])
}
/// The inside of a window, without its title bar and edges, on the desktop.
pub fn inside(window: usize) -> [i32; 4] {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        let mut at = POINT { x: 0, y: 0 };
        GetClientRect(window as _, &mut r);
        ClientToScreen(window as _, &mut at);
        [at.x, at.y, r.right.max(1), r.bottom.max(1)]
    }
}

/// A button the model clicked once and wants pressed whenever it shows up in the same program. The size of the window
/// it was in is kept, because a game draws everything larger or smaller with its window.
struct Button { name: String, program: String, size: [i32; 2], looks: Vec<Patch> }

/// Remembered buttons outlast a restart, so they are kept beside the controller.
fn load_buttons(folder: &Path) -> Vec<Button> {
    let kept: Value = folder.parent().and_then(|f| fs::read(f.join("buttons.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    kept.as_array().into_iter().flatten().filter_map(|b| {
        let looks: Vec<Patch> = b["looks"].as_array()?.iter().filter_map(|l| {
            let (wide, high, pixels) = (l[0].as_u64()? as usize, l[1].as_u64()? as usize, BASE64_STANDARD.decode(l[2].as_str()?).ok()?);
            if pixels.len() == wide.checked_mul(high)?.checked_mul(4)? { Patch::new(pixels, wide, high) } else { None }
        }).collect();
        if looks.is_empty() { return None; }
        Some(Button { name: b["name"].as_str()?.into(), program: b["program"].as_str()?.into(), size: [b["size"][0].as_i64()?.max(1) as i32, b["size"][1].as_i64()?.max(1) as i32], looks })
    }).collect()
}
fn save_buttons(folder: &Path, buttons: &[Button]) {
    let list: Vec<Value> = buttons.iter().map(|b| json!({ "name": b.name, "program": b.program, "size": b.size,
        "looks": b.looks.iter().map(|l| { let (wide, high, pixels) = l.parts(); json!([wide, high, BASE64_STANDARD.encode(pixels)]) }).collect::<Vec<_>>() })).collect();
    if let Some(to) = folder.parent() { let _ = fs::write(to.join("buttons.json"), json!(list).to_string()); }
}

/// Kept beside the controller, like the buttons.
fn load_ways(folder: &Path) -> BTreeMap<String, Way> {
    let kept: BTreeMap<String, String> = folder.parent().and_then(|f| fs::read(f.join("ways.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // Tried by hand: Paint takes only the real mouse.
    [("mspaint.exe".to_string(), Way::Real)].into_iter().chain(kept.into_iter().filter_map(|(p, w)| Some((p, Way::named(&w)?)))).collect()
}
fn save_ways(folder: &Path, ways: &BTreeMap<String, Way>) {
    let list: BTreeMap<&String, &str> = ways.iter().map(|(p, w)| (p, w.name())).collect();
    if let Some(to) = folder.parent() { let _ = fs::write(to.join("ways.json"), json!(list).to_string()); }
}

/// The model's own mouse.
impl Computer {
    /// The window that is looked at and used: the model's own, or the one in front.
    fn mine(&self) -> usize { self.work.as_ref().map_or_else(front, |w| w.window) }
    /// That window and a small copy of what it shows.
    fn glance(&self) -> (usize, Vec<u8>) {
        let Some(w) = &self.work else { return glance() };
        (w.window, shown(w.window).map_or_else(|_| vec![0; 960 * 540 * 4], |(p, wide, high)| thin(&p, wide as usize, high as usize, 960, 540)))
    }
    /// A part of the desktop at its own size. In the model's window it is as that window shows it, whatever lies over it.
    fn cut(&self, area: [i32; 4]) -> Vec<u8> {
        let Some(w) = &self.work else { return copy(area, area[2], area[3]) };
        let ([left, top, ..], mut out) = (place(w.window), vec![0; (area[2] * area[3] * 4) as usize]);
        let Ok((p, wide, high)) = shown(w.window) else { return out };
        for y in 0..area[3] { for x in 0..area[2] {
            let (from_x, from_y) = (area[0] - left + x, area[1] - top + y);
            if from_x < 0 || from_y < 0 || from_x >= wide || from_y >= high { continue; }
            let (from, to) = (((from_y * wide + from_x) * 4) as usize, ((y * area[2] + x) * 4) as usize);
            out[to..to + 4].copy_from_slice(&p[from..from + 4]);
        } }
        out
    }
    /// The same as a photograph, that many times smaller.
    fn photo(&self, area: [i32; 4], scale: f64) -> Result<image::RgbImage, String> {
        if self.work.is_none() { return photograph(area, scale); }
        let rgb = self.cut(area).chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        let whole = image::RgbImage::from_raw(area[2] as u32, area[3] as u32, rgb).ok_or("the picture has the wrong size")?;
        let size = |n: i32| ((n as f64 / scale).round() as u32).max(1);
        Ok(image::imageops::resize(&whole, size(area[2]), size(area[3]), image::imageops::FilterType::Triangle))
    }

    /// From now on the model sees and uses this window alone, also behind others.
    fn work_in(&mut self, words: &str) -> Result<Value, String> {
        let words = words.trim().to_lowercase();
        if words.is_empty() { return Err("window is missing.".into()); }
        let window = named(&words).ok_or_else(|| {
            format!("No open window has \"{words}\" in its title. The tool window can open it. Open are: {}.", open_ones())
        })?;
        if ours(window) { return Err("That is Tephra itself, which belongs to the user.".into()); }
        if !pointer::choice(&self.folder).own { return self.before(window, "You use the user's own mouse, as they want it. "); }
        self.take(window, "")
    }
    /// Without a mouse of its own: brings the window to the front and shows the screen it is on.
    fn before(&mut self, window: usize, note: &str) -> Result<Value, String> {
        edge::here();
        let came = bring(window);
        let [left, top, wide, high] = place(window);
        let (x, y) = (left + wide / 2, top + high / 2);
        let on = screens().iter().position(|s| x >= s[0] && x < s[0] + s[2] && y >= s[1] && y < s[1] + s[3]).unwrap_or(0);
        let mut now = self.see(Some(on as u64 + 1))?;
        let front = if came { "" } else { "Windows did not let the window come to the front. " };
        now[1]["text"] = json!(format!("{note}{front}{}", now[1]["text"].as_str().unwrap_or_default()));
        Ok(now)
    }
    fn take(&mut self, window: usize, note: &str) -> Result<Value, String> {
        edge::here();
        if quiet::class(window) == "SALFRAME" { quiet::started(window); }
        let note = format!("{note}{}", self.ways_of_sheets(window));
        let program = program(window);
        let known = self.ways.get(&program).copied().unwrap_or_else(|| quiet::guess(window));
        let way = allowed(known, pointer::choice(&self.folder).share);
        self.work = Some(Work { window, program, way, last: None, cursor: false, focus: 0, by_name: false, over: 0, game: pointer::game(window, &path_of(window)), looks: pointer::game(window, &path_of(window)) });
        (self.seen, self.dull, self.settle, self.restless) = (None, (0.0, 0.0, 0), Settle::new(960), 0);
        // A browser that has its page ready by the first click answers at once what is there.
        if self.work.as_ref().is_some_and(|w| !w.game) { let [left, top, wide, high] = place(window); ask::wake(window, left + wide / 2, top + high / 2); }
        // From the first moment on, the user's mouse is kept from a game that follows it.
        let shielded = self.work.as_ref().is_some_and(|w| w.looks) && !pointer::choice(&self.folder).share && !minimized(window) && popups(window).is_empty();
        if shielded && front() != window { self.lingering = None; self.lingering = quiet::Aside::cover(window); }
        else if shielded { self.lingering = None; if let Ok(Some(aside)) = quiet::Aside::begin(window) { self.own_input = aside.tick; self.lingering = Some(aside.linger()); } }
        self.show(&format!("{note}You work in {} by yourself now, with your own mouse. {}", title(window), if way == Way::Real { BORROWS } else if known == Way::Real { KEEPS } else { "" }))
    }

    /// The quick ways in Excel, told once: a small budget took over three minutes of clicks on single cells and the ribbon.
    fn ways_of_sheets(&mut self, window: usize) -> &'static str {
        if quiet::cells(window).is_none() || std::mem::replace(&mut self.sheets_told, true) { return ""; }
        "Quick in Excel, several in one steps call: type puts in a whole table as one text, with tabs between the cells and new lines between the rows. A range is selected with press ctrl+g, type A1:D9, press enter. For what is selected, ctrl+b is bold, ctrl+shift+4 money, ctrl+shift+5 percent, ctrl+t with enter makes a styled table, and alt+h, then o, then i makes the columns as wide as what is in them. "
    }
    /// The window an action is meant for that the model should have for itself but has not asked for: a game, or a program it
    /// has worked in that way before. Without this, its first clicks there would take the user's mouse.
    fn unasked(&self, name: &str, a: &Value) -> Result<Option<usize>, String> {
        if self.work.is_some() || !pointer::choice(&self.folder).own { return Ok(None); }
        // Keys that Windows itself takes would go through the user's keyboard.
        let list = if name == "steps" { a["steps"].as_array().map_or(&[][..], |l| l) } else { std::slice::from_ref(a) };
        for s in list {
            let k = keys(s);
            if k.iter().any(|k| ["win", "super", "meta", "cmd", "command"].contains(&k.as_str())) || k.iter().any(|k| k == "alt") && k.iter().any(|k| k == "tab") { return Err(USERS.into()); }
        }
        let window = self.aimed(name, a);
        if window.is_some_and(|w| places::system(&quiet::class(w))) { return Err(USERS.into()); }
        Ok(window.filter(|w| *w != 0 && !ours(*w)))
    }
    fn aimed(&self, name: &str, a: &Value) -> Option<usize> {
        Some(match aim(name, a)? {
            Aim::At(a) => {
                let p = self.point(a, "x", "y").ok()?;
                root(p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32)
            }
            Aim::Named(words) => named(&words)?,
            Aim::Front => front(),
        })
    }

    /// Opens a program if it is not open, puts its window where it is wanted, and gives it to the model.
    /// Shows Tephra's own window or minimizes it. Others may have Tephra in their title as well, so it is told by its program.
    fn tephra(&mut self, a: &Value) -> Result<Value, String> {
        let own = || windows().into_iter().find(|w| title(*w) == "Tephra" && ours(*w));
        if a["minimize"] == true {
            if let Some(w) = own() { unsafe { ShowWindowAsync(w as _, SW_MINIMIZE); } sleep(Duration::from_millis(400)); }
            return self.show("Tephra's window is minimized. ");
        }
        if own().is_none() {
            // It is hidden beside the clock. Starting Tephra again brings it back.
            std::env::current_exe().and_then(|exe| Command::new(exe).spawn()).map_err(text)?;
            for _ in 0..40 { if own().is_some() { break; } sleep(Duration::from_millis(100)); }
        }
        let w = own().ok_or("Tephra's window did not come. Ask the user to click its icon beside the clock.")?;
        self.lingering = None;
        let came = bring(w);
        if a["maximize"] == true { let _ = places::fill(w); }
        // What it shows is on the screen, not in the window the model worked in.
        self.work = None;
        self.seen = None;
        let middle = { let r = place(w); (r[0] + r[2] / 2, r[1] + r[3] / 2) };
        let screen = screens().iter().position(|s| middle.0 >= s[0] && middle.0 < s[0] + s[2] && middle.1 >= s[1] && middle.1 < s[1] + s[3]).unwrap_or(0) + 1;
        let mut now = self.see(Some(screen as u64))?;
        now[1]["text"] = json!(format!("{} To go on in a game or program, call work_in. {}", if came { "Tephra's own window is in front now." } else { "Windows did not let Tephra come to the front." }, now[1]["text"].as_str().unwrap_or_default()));
        Ok(now)
    }
    fn window(&mut self, a: &Value) -> Result<Value, String> {
        let words = a["window"].as_str().unwrap_or_default().trim().to_lowercase();
        let (all, chat, mut said) = (screens(), self.who.as_ref().map(|w| w.session.clone()).unwrap_or_default(), String::new());
        if let Some(monitor) = a["monitor"].as_str() {
            said = edge::choose(&self.folder, &chat, monitor, a["always"] == true, &all)?;
            if words.is_empty() { return Ok(json!([{ "type": "text", "text": said }])); }
        }
        if words.is_empty() { return Err("window is missing.".into()); }
        if ["tephra", "tephra app", "tephra window", "the tephra window"].contains(&words.as_str()) { return self.tephra(a); }
        if a["minimize"] == true {
            let window = named(&words).filter(|w| !ours(*w)).ok_or(format!("No open window has \"{words}\" in its title."))?;
            unsafe { ShowWindowAsync(window as _, SW_MINIMIZE); }
            sleep(Duration::from_millis(400));
            return self.show(&format!("{} is minimized. ", title(window)));
        }
        let find = || {
            let fits: Vec<usize> = windows().into_iter().filter(|w| title(*w).to_lowercase().contains(&words) && !ours(*w)).collect();
            fits.iter().copied().find(|w| title(*w).to_lowercase().starts_with(&words)).or(fits.first().copied())
        };
        let (user, mut opened) = (front(), "");
        let wanted = if a["screen"].is_null() { edge::wanted(&self.folder, &chat, &all) } else { None };
        // To the middle of the monitor the user chose, filling it if it filled another.
        let send = |w: usize, at: usize| {
            let r = place(w);
            let middle = (r[0] + r[2] / 2, r[1] + r[3] / 2);
            let on = |s: &[i32; 4]| middle.0 >= s[0] && middle.0 < s[0] + s[2] && middle.1 >= s[1] && middle.1 < s[1] + s[3];
            let Some(screen) = all.get(at).filter(|s| !on(*s)) else { return };
            let full = unsafe { IsZoomed(w as _) } != 0;
            places::put(w, places::fit(*screen, 1.0, r, [None; 4]));
            if full { let _ = places::fill(w); }
        };
        edge::glowed();
        let window = 'found: {
            if let Some(w) = app_window(&words) { break 'found w; }
            let spot = places::spot(&words);
            if let Some((name, _)) = spot { if let Some(w) = app_window(name) { break 'found w; } }
            let (link, mut app) = if spot.is_some() { (None, None) } else { in_start_menu(&words) };
            if spot.is_none() && link.is_none() && app.is_none() {
                // An app of just that name comes before a window that only has the words somewhere in its title, and that before an app
                // that only has them in its name.
                let apps = places::start_apps();
                app = places::match_start_app(&apps, &words, true);
                if app.is_none() {
                    if let Some(w) = find() { break 'found w; }
                    app = places::match_start_app(&apps, &words, false);
                }
            }
            let name = match (&link, &app) {
                _ if spot.is_some() => spot.unwrap_or_default().0.to_string(),
                (Some(l), _) => l.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                (_, Some((name, _))) => name.clone(),
                _ => {
                    // "Claude Desktop" is called Claude.
                    if let Some(bare) = crate::aimed::bare_name(&words) { let mut b = a.clone(); b["window"] = json!(bare); return self.window(&b); }
                    return Err(format!("No open window and nothing in the Start menu has \"{words}\" in its name."));
                }
            };
            if let Some(w) = app_window(&name) { break 'found w; }
            // Windows starts programs on the desktop of the user. Whoever works on another one, as the play tests do, must not open anything there.
            if !places::users_desktop() { return Err(format!("{name} cannot be opened from here. Use what is open already.")); }
            let before = windows();
            if !if let Some((_, id)) = spot { places::open_spot(id) } else { link.as_ref().map_or_else(|| app.as_ref().is_some_and(|(_, id)| places::open_app(id)), |l| places::open(l)) } { return Err(format!("Windows could not open {name}.")); }
            opened = "It was opened. ";
            /// After this, a new window is taken for the program's even if it is called otherwise.
            const OTHERWISE: Duration = Duration::from_secs(20);
            let new = |w: &usize| !before.contains(w) && title(*w) != NO_TITLE && unsafe { GetWindow(*w as _, GW_OWNER) as usize } == 0 && !places::system(&quiet::class(*w)) && !ours(*w);
            let began = Instant::now();
            loop {
                if self.stopped.load(Ordering::Relaxed) { return Err("Stopped.".into()); }
                let came = app_window(&words).or_else(|| app_window(&name)).or_else(|| if began.elapsed() > OTHERWISE { windows().into_iter().find(new) } else { None });
                if let Some(w) = came { if let Some((at, _)) = wanted { send(w, at); } sleep(Duration::from_millis(1500)); if unsafe { IsWindow(w as _) } != 0 { break w; } }
                if began.elapsed() > Duration::from_secs(25) { return Err(format!("{name} was started, but no window of it has come yet. If it takes long to load, as some games do, use wait and then call this again. Or what you look for is in a window that is open already: {}.", open_ones())); }
                sleep(Duration::from_millis(250));
            }
        };
        let number = |k: &str| a[k].as_f64();
        let asked = [number("x"), number("y"), number("width"), number("height")];
        let screens = &all;
        // What the model looks for may have been open all along, in another window than it thought.
        if !opened.is_empty() {
            let rest: Vec<String> = windows().into_iter().filter(|w| *w != window && !minimized(*w) && !ours(*w)).map(title).filter(|t| t != NO_TITLE).take(12).collect();
            if !rest.is_empty() { opened = "It was opened, as it was not open before. "; said += &format!("Open besides it are: {}. ", rest.join("; ")); }
        }
        // One that was open goes there once, as the user named it. Minimized it stays as it is.
        if let Some((at, gone)) = wanted.filter(|_| edge::first(window) && (!opened.is_empty() || a["front"] == true || !minimized(window))) {
            send(window, at);
            if gone { said += "The monitor the user chose is switched off or unplugged, so this is on the main one. Tell them. "; }
        }
        if a["screen"].is_u64() || asked.iter().any(Option::is_some) {
            let now = place(window);
            let middle = (now[0] + now[2] / 2, now[1] + now[3] / 2);
            let on = screens.iter().position(|s| middle.0 >= s[0] && middle.0 < s[0] + s[2] && middle.1 >= s[1] && middle.1 < s[1] + s[3]).unwrap_or(0);
            let at = a["screen"].as_u64().map_or(on, |n| (n as usize).wrapping_sub(1));
            let screen = *screens.get(at).ok_or_else(|| format!("There is no screen {}. This PC has {}.", at.wrapping_add(1), screens.len()))?;
            let scale = (screen[2].max(screen[3]) as f64 / LONGEST as f64).max(1.0);
            places::put(window, places::fit(screen, scale, now, asked));
            let is = place(window);
            let small = |n: i32| (n as f64 / scale).round();
            said += &format!("It is on screen {} now, at {}, {} and {} x {} in size. ", at + 1, small(is[0] - screen[0]), small(is[1] - screen[1]), small(is[2]), small(is[3]));
        }
        // On 2027-01-01 it wrote into the right window on the second monitor, and the user saw nothing of it on the first.
        if opened.is_empty() && a["screen"].is_null() && wanted.is_none() && !minimized(window) { if let Some(at) = elsewhere(place(window), &all) {
            said += &format!("This window is open on screen {at}, not on the main one, where the user may be looking. Tell them that it is on their other monitor. If they want to see it here, call window again with screen 1. ");
        } }
        if a["maximize"] == true { said += if places::fill(window) { "It fills its screen now. " } else { "It did not maximize. " }; }
        // Somebody who asks Tephra to open something wants to see it. Otherwise the user goes on where they were, also when a
        // program comes to the front by itself.
        if a["front"] == true || !opened.is_empty() && (user == window || ours(user)) {
            if !bring(window) { said += "Windows did not let it come to the front. "; }
        } else if front() == window && user != window && user != 0 { bring(user); }
        if pointer::choice(&self.folder).own { return self.take(window, &(opened.to_string() + &said)); }
        let ways = self.ways_of_sheets(window);
        self.before(window, &(opened.to_string() + &said + ways))
    }

    /// Carries actions out in the model's window with messages, so that the user's mouse and front window stay as they are.
    /// Only if the user shares their mouse: with the window in front and their hand still, mouse actions go through it.
    fn quietly(&mut self, actions: &[Value], wait: bool) -> Result<String, String> {
        if self.work.is_none() { return Ok(String::new()); }
        let pre = self.pre_glance.take();
        if wait {
            self.settle = self.settle.next();
            let (gw, gp) = pre.unwrap_or_else(|| self.glance());
            self.settle.look(gw, gp, Instant::now());
        }
        self.used_front = false;
        let share = pointer::choice(&self.folder).share;
        let Some(w) = self.work.as_mut() else { return Ok(String::new()) };
        let (window, way) = (w.window, w.way);
        let spot = |a: &Value| Some((a["point"]["x"].as_f64()? as i32, a["point"]["y"].as_f64()? as i32));
        let millis = |a: &Value, k: &str, or: u64| Duration::from_millis(a[k].as_u64().unwrap_or(or));
        let (game, pointer) = (w.game, self.pointer.clone());
        let go = |at: (i32, i32), press: bool| {
            let mut p = pointer.lock().unwrap_or_else(|e| e.into_inner());
            *p = pointer::Place { window, at, game, moved: Some(Instant::now()), pressed: if press { Some(Instant::now() + Duration::from_millis(60)) } else { p.pressed } };
        };
        let asked = SystemTime::now();
        let (mut n, mut was) = (0, 0);
        self.pressed = false;
        // A menu or another window that lies over it would close if the front changed.
        let pointed: Vec<(i32, i32)> = actions.iter().filter_map(|a| [&a["from"], &a["to"], &a["target"]].into_iter().find_map(spot)).collect();
        let bare = self.bare.contains(&w.program) && actions.iter().any(|a| a["action"] == "hold_key" && MOVES.contains(&a["key"].as_str().unwrap_or_default()));
        if bare { self.lingering = None; }
        // A game that lies behind another window but can be seen gets the user's movements as well.
        if w.looks && !share && self.lingering.as_ref().is_none_or(|l| !l.alive()) && front() != window && !minimized(window) { self.lingering = quiet::Aside::cover(window); }
        if w.looks && !share && !bare && self.lingering.is_none() && front() == window && pointed.iter().all(|p| under(window, *p) == window) {
            // What the user types in that moment would be lost, so their hands have to rest first.
            let began = Instant::now();
            while user_idle_ms(self.own_input) < RESTS && began.elapsed() < Duration::from_secs(3) { sleep(Duration::from_millis(20)); }
            match quiet::Aside::begin(window) {
                Ok(Some(aside)) => {
                    self.own_input = aside.tick;
                    self.lingering = Some(aside.linger());
                }
                Ok(None) => {}
                Err(why) if game => return Ok(format!("It was not carried out: {why} ")),
                Err(_) => {}
            }
        }
        // The action itself says where the mouse is.
        if let Some(l) = &self.lingering { l.rests(None); }
        while n < actions.len() {
            if n > 0 && (talks(&self.folder) || spoke(&self.folder).is_some_and(|at| at > asked)) { self.carried = Some(n); return Ok(format!("{n} of {} actions were carried out, then the user talked to you. ", actions.len())); }
            if self.stopped.load(Ordering::Relaxed) { return Err("Stopped.".into()); }
            let a = &actions[n];
            self.resting = None;
            // The same click again right after it is a double click.
            let same = actions[n..].iter().take_while(|b| *b == a).count();
            let keyed = keyed(window);
            // A message that came up in between would take the rest of the keys.
            if n > 0 && keyed != was && ["type_text", "hold_key", "hotkey"].contains(&a["action"].as_str().unwrap_or_default()) && keyed == dialog(window) {
                self.carried = Some(n);
                return Ok(format!("a window has opened: \"{}\". Look at it first. ", title(keyed)));
            }
            was = keyed;
            let within = |(x, y): (i32, i32)| { let r = place(keyed); x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3] };
            let target = match quiet::focus(keyed) {
                Some(f) => { if keyed == window { w.focus = f; } else { w.over = f; } f }
                None if keyed == window && (w.by_name || w.last.is_none()) && quiet::part_of(w.focus, window) => w.focus,
                None if keyed != window && quiet::part_of(w.over, keyed) => w.over,
                None if quiet::canvas(keyed) != 0 => quiet::canvas(keyed),
                None => quiet::typing(keyed, w.last.filter(|p| keyed == window || within(*p))),
            };
            if ["drag", "move_pointer", "scroll"].contains(&a["action"].as_str().unwrap_or_default()) { w.by_name = false; }
            let (began, first) = (Instant::now(), n);
            let mut clicked = same;
            let enough = || talks(&self.folder) || self.stopped.load(Ordering::Relaxed) || spoke(&self.folder).is_some_and(|at| at > asked);
            let done = match a["action"].as_str().unwrap_or_default() {
                "drag" => {
                    let (from, to) = (spot(&a["from"]).ok_or("the point is missing")?, spot(&a["to"]).ok_or("the point is missing")?);
                    w.last = Some(to);
                    go(from, true);
                    if from != to { go(to, false); }
                    if from == to {
                        n += same - 1;
                        if can_front_mouse(share, window, from, self.own_input) {
                            if let Some((orig, placed)) = self.restore_cursor.take() { quiet::restore_cursor(orig, placed); }
                            self.used_front = true;
                            quiet::front_click(from, a["button"].as_str().unwrap_or("left"), same, millis(a, "duration_ms", PRESS)).map(|tick| { self.own_input = tick; })
                        } else {
                            quiet::click(under(window, from), way, from, a["button"].as_str().unwrap_or("left"), same, millis(a, "duration_ms", PRESS), a["double"] == true, &enough).map(|n| clicked = n)
                        }
                    } else if can_front_mouse(share, window, from, self.own_input) && owner(root(to.0, to.1)) == owner(window) {
                        if let Some((orig, placed)) = self.restore_cursor.take() { quiet::restore_cursor(orig, placed); }
                        self.used_front = true;
                        quiet::front_drag(from, to, millis(a, "duration_ms", 500)).map(|tick| { self.own_input = tick; })
                    } else {
                        quiet::drag(under(window, from), way, from, to, millis(a, "duration_ms", 500))
                    }
                }
                "move_pointer" => {
                    let to = spot(&a["target"]).ok_or("the point is missing")?;
                    w.last = Some(to);
                    go(to, false);
                    if can_front_mouse(share, window, to, self.own_input) {
                        if let Some((orig, placed)) = self.restore_cursor.take() { quiet::restore_cursor(orig, placed); }
                        self.used_front = true;
                        quiet::front_hover(to).map(|(restore, tick)| { self.restore_cursor = restore; self.own_input = tick; })
                    } else {
                        let over = under(window, to);
                        let done = quiet::hover(over, way, to);
                        self.resting = quiet::rest(over, way, to);
                        done
                    }
                }
                "scroll" => {
                    let at = spot(&a["target"]).ok_or("the point is missing")?;
                    w.last = Some(at);
                    go(at, false);
                    if can_front_mouse(share, window, at, self.own_input) {
                        if let Some((orig, placed)) = self.restore_cursor.take() { quiet::restore_cursor(orig, placed); }
                        self.used_front = true;
                        quiet::front_wheel(at, a["direction"].as_str().unwrap_or("down"), a["amount"].as_i64().unwrap_or(5) as i32).map(|tick| { self.own_input = tick; })
                    } else {
                        quiet::wheel(under(window, at), way, at, a["direction"].as_str().unwrap_or("down"), a["amount"].as_i64().unwrap_or(5) as i32)
                    }
                }
                "type_text" => {
                    let words = a["text"].as_str().unwrap_or_default();
                    // A field that takes its whole text from outside needs no keys at all.
                    if a["replace"] == true && w.last.filter(|_| w.cursor).is_some_and(|(x, y)| ask::fill(under(window, (x, y)), x, y, words)) { Ok(()) }
                    else {
                        let gap = if !w.game && words.chars().count() > 24 { Duration::from_millis(2) } else { Duration::from_millis(KEY_GAP) };
                        let ready = if a["replace"] == true { quiet::empty(target) } else { Ok(()) };
                        match ready.and_then(|_| quiet::text(target, words, gap, &enough)) {
                            Ok(None) => Ok(()),
                            Ok(Some(typed)) => {
                                self.carried = Some(n);
                                return Ok(cut_short(words, typed, a["replace"] == true));
                            }
                            Err(e) => Err(e),
                        }
                    }
                }
                // Such a game asks whether an arrow is down on the real keyboard. With the shield in front the key goes nowhere but there.
                "hold_key" if (w.looks || self.hard.contains(&w.program)) && MOVES.contains(&a["key"].as_str().unwrap_or_default()) && (self.lingering.as_ref().is_some_and(|l| l.fronted && l.alive()) || front() == window && user_idle_ms(self.own_input) >= RESTS) => {
                    let key = a["key"].as_str().unwrap_or_default();
                    quiet::front_press(window, key, millis(a, "duration_ms", HOLD), &enough).map(|tick| { self.own_input = tick; self.pressed = true; sleep(APART); })
                }
                "hold_key" => quiet::press(target, &[a["key"].as_str().unwrap_or_default().to_string()], millis(a, "duration_ms", HOLD),
                    &|| talks(&self.folder) || self.stopped.load(Ordering::Relaxed) || spoke(&self.folder).is_some_and(|at| at > asked)),
                "hotkey" => { if veil::was_asleep(window) { quiet::in_use(window); sleep(Duration::from_millis(60)); } quiet::press(if keyed == window && whole(&a["keys"]) { quiet::sheet(window, target) } else { target }, &a["keys"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>(), Duration::from_millis(HOLD), &|| false) }
                other => Err(format!("{other} is not possible in a window of your own.")),
            };
            // What was done before it is known, so that it is not done a second time.
            if let Err(why) = done { self.carried = Some(first); return Ok(format!("It was not carried out: {why} ")); }
            // The model has to know what was cut short, or it takes the whole of it for done.
            if clicked < same {
                self.carried = Some(first + clicked);
                return Ok(format!("{} of {} actions were carried out, then the user talked to you. ", first + clicked, actions.len()));
            }
            let (took, wanted) = (began.elapsed(), millis(a, "duration_ms", 0));
            if ["hold_key", "drag"].contains(&a["action"].as_str().unwrap_or_default()) && wanted > Duration::from_millis(600) && took + Duration::from_millis(200) < wanted {
                self.carried = Some(n + 1);
                return Ok(format!("It was held for {:.1} of {:.1} seconds, then let go, as the user talked to you. ", took.as_secs_f64(), wanted.as_secs_f64()));
            }
            n += 1;
            if n < actions.len() { sleep(GAP); }
        }
        // A dialog that these keys opened may lose the text cursor when the user goes on elsewhere.
        if let (over, Some(w)) = (keyed(window), self.work.as_mut()) { if let Some(f) = quiet::focus(over) { if over == window { w.focus = f; } else { w.over = f; } } }
        let end = Instant::now();
        // What shows under a mouse that rests there takes a moment.
        let rests = self.lingering.is_some() && actions.last().is_some_and(|a| a["action"] == "move_pointer");
        self.lie();
        if !wait {
            sleep(GAP);
            return Ok(String::new());
        }
        let least = if rests || self.resting.is_some() || self.restore_cursor.is_some() { quiet::SHOWS } else { Duration::ZERO };
        loop {
            let done = self.settled(end, asked);
            if done && (end.elapsed() >= least || self.stopped.load(Ordering::Relaxed) || spoke(&self.folder).is_some_and(|at| at > asked)) { break; }
            sleep(Duration::from_millis(5));
        }
        Ok(String::new())
    }

    /// For a program that takes only the real mouse: brings its window to the front for a moment, and then gives the user their
    /// window and mouse back.
    fn borrowing(&mut self, actions: &[Value]) -> Result<String, String> {
        let (window, user) = (self.mine(), front());
        let mut mouse = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut mouse); }
        if user != window && !bring(window) { return Ok("It was not carried out: that window would not come to the front. ".into()); }
        let mut done = self.really(actions);
        // The rest of a long text would go to the user's own window, if that came back while the keys are still being pressed.
        if user != window { if let Some(told) = self.pending.take() {
            let began = Instant::now();
            let answer = loop {
                match told.recv_timeout(Duration::from_millis(20)) {
                    Ok(a) => break Some(a),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                    Err(_) if self.stopped.load(Ordering::Relaxed) || began.elapsed() > Duration::from_secs(60) => break None,
                    Err(_) => {}
                }
            };
            match answer.map(|a| self.outcome(a)) {
                Some(Ok(())) => {}
                Some(Err(why)) => done = done.map(|n| format!("{n}It was not carried out to the end: {} ", String::from(why))),
                None => { halt(&self.running); done = done.map(|n| format!("{n}It was cut short, so look what of it arrived. ")); }
            }
        } }
        if user != window { unsafe { SetForegroundWindow(user as _); } }
        unsafe { SetCursorPos(mouse.x, mouse.y); }
        done
    }

    /// Learns from a click how the program in the model's window takes them. Says so when Tephra goes over to another way.
    fn learn(&mut self, answered: bool) -> &'static str {
        if self.used_front { return ""; }
        let Some(w) = self.work.as_mut() else { return "" };
        // A click in front that did nothing may have gone to the user's mouse. The next one is kept apart from it.
        if !answered && front() == w.window { w.looks = true; }
        if self.dull.2 == 0 {
            if (answered || self.rounds.warm()) && self.ways.insert(w.program.clone(), w.way) != Some(w.way) { save_ways(&self.folder, &self.ways); }
            return "";
        }
        // Once a click has worked in a program, one that changes nothing is a miss and not the wrong way.
        if self.dull.2 < 2 || self.ways.get(&w.program).is_some_and(|w| *w != Way::Real) { return ""; }
        let Some(way) = w.way.next() else { return "" };
        if way != allowed(way, pointer::choice(&self.folder).share) { self.dull.2 = 0; return KEEPS; }
        (w.way, self.dull.2) = (way, 0);
        if way == Way::Real { BORROWS } else { "That window took no notice of your clicks, so Tephra sends them in another way from now on. Try the same again. " }
    }
}
/// The way a program may be used: never with the user's mouse, unless they share it.
fn allowed(way: Way, share: bool) -> Way { if way == Way::Real && !share { Way::Held } else { way } }
const CIRCLES: &str = "NOT CARRIED OUT, because you are going in circles. Do not do this again, nor the same with other points. Look at what the picture really shows and compare it with what you believed: a step that you think failed may have worked, only otherwise than you expected, for example in another color. Then tell the user in one sentence what was in the way and what you do instead, and do that. ";
const KEEPS: &str = "This program takes no clicks and few keys from your own mouse and keyboard. Use its buttons and fields with use_control, which works there. Only for what has no name, such as drawing on a canvas, it needs the user's real mouse: ask them to turn on \"Share my mouse\" in Tephra's Settings under \"Use this PC\", and do not turn it on yourself. ";
const BORROWS: &str = "This program takes no clicks from your own mouse. Use its buttons, colors, menus and fields by name with use_control, which is quicker and needs no mouse, also if you clicked them earlier in this chat. Only for what has no name, such as drawing on a canvas, Tephra borrows the user's mouse for a moment at each action. ";
/// A picture in another size. Made smaller, each pixel is the mean of those it stands for, which takes 4 ms for a window that
/// fills a large screen, where the library takes 53.
fn resized(raw: &[u8], wide: u32, high: u32, to_wide: u32, to_high: u32) -> Option<image::RgbImage> {
    let (w, h, tw, th) = (wide as usize, high as usize, to_wide as usize, to_high as usize);
    if raw.len() != w * h * 4 || raw.is_empty() || tw == 0 || th == 0 { return None; }
    if tw >= w || th >= h {
        let rgb = raw.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        let whole = image::RgbImage::from_raw(wide, high, rgb)?;
        return Some(if (tw, th) == (w, h) { whole } else { image::imageops::resize(&whole, to_wide, to_high, image::imageops::FilterType::Triangle) });
    }
    let across: Vec<(usize, usize)> = (0..tw).map(|x| (x * w / tw, ((x + 1) * w).div_ceil(tw).min(w))).collect();
    let mut out = vec![0u8; tw * th * 3];
    let rows = th.div_ceil(4);
    std::thread::scope(|s| for (n, part) in out.chunks_mut(rows * tw * 3).enumerate() {
        let across = &across;
        s.spawn(move || {
            let mut sum = vec![0u32; w * 3];
            for (j, line) in part.chunks_exact_mut(tw * 3).enumerate() {
                let y = n * rows + j;
                let (top, end) = (y * h / th, ((y + 1) * h).div_ceil(th).min(h));
                sum.fill(0);
                for row in top..end {
                    for (s, p) in sum.chunks_exact_mut(3).zip(raw[row * w * 4..(row + 1) * w * 4].chunks_exact(4)) { s[0] += p[2] as u32; s[1] += p[1] as u32; s[2] += p[0] as u32; }
                }
                for (o, &(left, right)) in line.chunks_exact_mut(3).zip(across) {
                    let all = ((right - left) * (end - top)) as u32;
                    for (c, o) in o.iter_mut().enumerate() { *o = ((left..right).map(|x| sum[x * 3 + c]).sum::<u32>() / all) as u8; }
                }
            }
        });
    });
    image::RgbImage::from_raw(to_wide, to_high, out)
}
/// Every so many pixels of a picture.
fn thin(from: &[u8], wide: usize, high: usize, to_wide: usize, to_high: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(to_wide * to_high * 4);
    for y in 0..to_high { let row = y * high / to_high * wide; for x in 0..to_wide { let i = (row + x * wide / to_wide) * 4; out.extend_from_slice(&from[i..i + 4]); } }
    out
}

impl Computer {
    /// Starts the controller in the background, unless it runs.
    fn wake(&mut self) -> Result<(), String> {
        if let Some(c) = &mut self.controller {
            if c.child.try_wait().map_err(text)?.is_none() { return Ok(()); }
            *self.running.lock().unwrap() = None;
            c.stop();
            (self.controller, self.state, self.pending) = (None, None, None);
        }
        if self.starting.is_none() {
            let folder = self.folder.clone();
            self.starting = Some(std::thread::spawn(move || Controller::start(&folder)));
        }
        Ok(())
    }
    fn controller(&mut self) -> Result<Line, String> {
        self.wake()?;
        if let Some(start) = self.starting.take() {
            let c = start.join().map_err(|_| "computer control could not start")??;
            *self.running.lock().unwrap() = Some(c.job);
            self.controller = Some(c);
        }
        Ok(self.controller.as_ref().unwrap().line.clone())
    }

    /// Screens count from 1, the main one first.
    fn see(&mut self, screen: Option<u64>) -> Result<Value, String> {
        self.after = None;
        // Naming a screen ends the work in one window.
        if screen.is_some() { self.work = None; self.last_glance = None; *self.pointer.lock().unwrap_or_else(|e| e.into_inner()) = Default::default(); }
        if self.work.as_ref().is_some_and(|w| unsafe { IsWindow(w.window as _) } == 0) {
            (self.work, self.seen, self.last_glance) = (None, None, None);
            let mut now = self.see(None)?;
            now[1]["text"] = json!(format!("The window you worked in is closed, so this is the user's screen. {}", now[1]["text"].as_str().unwrap_or_default()));
            return Ok(now);
        }
        if let Some((window, last)) = self.work.as_ref().map(|w| (w.window, w.last)) { return self.see_own(window, last); }
        self.wake()?;
        let screens = screens();
        let at = screen.map_or_else(|| self.seen.as_ref().map_or(0, |s| s.screen), |n| (n as usize).wrapping_sub(1));
        let place = *screens.get(at).ok_or_else(|| format!("There is no screen {}. This PC has {}.", at.wrapping_add(1), screens.len()))?;
        let front = front();
        let scale = (place[2].max(place[3]) as f64 / LONGEST as f64).max(1.0);
        let small = photograph(place, scale)?;
        let (width, height) = small.dimensions();
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&small).map_err(text)?;
        let mut tip = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut tip); }
        let (x, y) = ((tip.x - place[0]) as f64 / scale, (tip.y - place[1]) as f64 / scale);
        let mouse = if x >= 0.0 && y >= 0.0 && x < width as f64 && y < height as f64 { format!(" The tip of the mouse is at {x:.0}, {y:.0}.") } else { String::new() };
        let others: String = (1..screens.len()).map(|n| format!(" Screen {} is {}.", n + 1, places::lies(screens[0], screens[n]))).collect();
        let r = self::place(front);
        let lies = [(r[0] - place[0]) as f64 / scale, (r[1] - place[1]) as f64 / scale, r[2] as f64 / scale, r[3] as f64 / scale];
        let mut lay = format!(" The window in front is at {:.0}, {:.0} and {:.0} x {:.0} in size.", lies[0], lies[1], lies[2], lies[3]);
        if let Some(s) = self.seen.as_ref().filter(|s| s.front == front && s.screen == at && s.lies.iter().zip(lies).any(|(a, b)| (a - b).abs() > 3.0)) {
            let (by_x, by_y) = (lies[2] / s.lies[2], lies[3] / s.lies[3]);
            lay += &format!(" It moved or changed size since your last picture. If everything in it grew or shrank with it, what was at x, y is now near x * {by_x:.3} + {:.0}, y * {by_y:.3} + {:.0}.", lies[0] - s.lies[0] * by_x, lies[1] - s.lies[1] * by_y);
        }
        self.seen = Some(Seen { lies, place: r, screen: at, x: place[0] as f64, y: place[1] as f64, width: width as f64, height: height as f64, scale, front, look: copy(place, width as i32, height as i32) });
        Ok(json!([
            { "type": "image", "mimeType": "image/jpeg", "data": BASE64_STANDARD.encode(jpeg) },
            { "type": "text", "text": format!("Screen {} of {}, {width} x {height} pixels.{others}{mouse}{lay} {IN_FRONT} {}", at + 1, screens.len(), title(front)) }
        ]))
    }

    /// The window as the model sees it, in a picture that has the same size whatever size the window has.
    fn framed(&self, area: [i32; 4], f: Frame) -> Result<image::RgbImage, String> {
        let shown = self.photo(area, f.scale)?;
        let mut whole = image::RgbImage::new(f.wide, f.high);
        let (left, top) = ((area[0] as f64 - f.x) / f.scale, (area[1] as f64 - f.y) / f.scale);
        image::imageops::replace(&mut whole, &shown, left.round() as i64, top.round() as i64);
        Ok(whole)
    }
    /// After a button that sends or orders something, a page takes a moment to answer. A picture of the old form made a model order three times.
    /// Waits until the page shows something new or the button is gone, and says so if neither happens.
    fn answer(&mut self, window: usize) -> String {
        let Some((mut name, mut at)) = self.sent.take() else { return String::new() };
        // Of a click only the point is known, so the page says what is there.
        if name.is_empty() { let Some(last) = self.work.as_ref().and_then(|w| w.last) else { return String::new() }; at = last; }
        let part = under(window, at);
        if !quiet::class(part).to_lowercase().contains("chrome") { return String::new(); }
        if name.is_empty() { let Some(n) = ask::reached(part, at.0, at.1).and_then(|l| l.into_iter().find(|n| !n.trim().is_empty())).filter(|n| crate::alone::commits(n)) else { return String::new() }; name = n; }
        let there = || ask::reached(part, at.0, at.1).is_some_and(|names| !covers(&names, &name));
        let (began, was) = (Instant::now(), self.glance().1);
        if !there() { return String::new(); }
        while began.elapsed() < Duration::from_millis(2500) && !self.stopped.load(Ordering::Relaxed) && !talks(&self.folder) {
            sleep(Duration::from_millis(80));
            if change(&was, &self.glance().1) >= 0.01 { sleep(Duration::from_millis(250)); return String::new(); }
        }
        if !there() { return String::new(); }
        format!("The page has not answered yet, and \"{name}\" is still there. It was pressed and may be at work: call wait, and do not press it again unless the page says that it failed. ")
    }
    fn see_own(&mut self, window: usize, last: Option<(i32, i32)>) -> Result<Value, String> {
        let waits = self.answer(window);
        if !minimized(window) { self.rest(window)?; }
        if minimized(window) {
            if !pointer::choice(&self.folder).unseen { return Err("The user has minimized the window you work in, so it shows nothing. Wait for them, or work in another window.".into()); }
            // First the watcher has to know that this window is in use. Otherwise it was minimized again at once.
            *self.watched.lock().unwrap_or_else(|e| e.into_inner()) = (window, Some(Instant::now()));
            veil::hide(window, &self.folder)?;
            sleep(Duration::from_millis(400));
        }
        let area = place(window);
        let (mut raw, mut rw, mut rh) = shown(window)?;
        // A window that is just closing, or has just opened, is black for a moment.
        for _ in 0..3 {
            if raw.iter().any(|b| *b > 8 && *b != 255) { break; }
            sleep(Duration::from_millis(80));
            if unsafe { IsWindow(window as _) } == 0 { return self.see(None); }
            (raw, rw, rh) = shown(window)?;
        }
        let f = Frame::around([area[0], area[1], rw.max(1), rh.max(1)]);
        let size = |n: i32| ((n as f64 / f.scale).round() as u32).max(1);
        let shown_img = resized(&raw, rw as u32, rh as u32, size(rw), size(rh)).ok_or("the picture has the wrong size")?;
        let mut small = image::RgbImage::new(f.wide, f.high);
        let (left, top) = ((area[0] as f64 - f.x) / f.scale, (area[1] as f64 - f.y) / f.scale);
        image::imageops::replace(&mut small, &shown_img, left.round() as i64, top.round() as i64);
        let g = (window, thin(&raw, rw as usize, rh as usize, 960, 540));
        self.last_glance = Some(g.clone());
        self.after = Some(g);
        let (width, height) = small.dimensions();
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&small).map_err(text)?;
        let mouse = last.map(|(x, y)| format!(" Your mouse is at {:.0}, {:.0}.", (x as f64 - f.x) / f.scale, (y as f64 - f.y) / f.scale)).unwrap_or_default();
        let look = small.pixels().flat_map(|p| [p[2], p[1], p[0], 0]).collect();
        let (wide, high) = (width as f64, height as f64);
        self.seen = Some(Seen { lies: [0.0, 0.0, wide, high], place: area, screen: 0, x: f.x, y: f.y, width: wide, height: high, scale: f.scale, front: window, look });
        let state = if unsafe { IsZoomed(window as _) } != 0 { "maximized" } else { "not maximized" };
        let over = keyed(window);
        let mut dialog = if over != window { format!(". A dialog of it is open over it and gets the keys instead, until it is answered or closed: {}", title(over)) } else { String::new() };
        // The window for saving can be larger than a small window it belongs to. The picture then showed an empty part of it, and the
        // model waited for the rest.
        if over != window && title(over) != NO_TITLE && cut_off(place(over), area) { dialog += &format!(". It is larger than your window, so this picture shows only a part of it. To see and use all of it, call work_in now with: {}", title(over)); }
        Ok(json!([
            { "type": "image", "mimeType": "image/jpeg", "data": BASE64_STANDARD.encode(jpeg) },
            { "type": "text", "text": format!("{waits}Your window by itself ({state}, {} x {} on screen), {width} x {height} pixels.{mouse} {IN_FRONT} {}{dialog}", area[2], area[3], title(window)) }
        ]))
    }

    /// Waits while the user drags a window or pulls at its edge. A click in the middle of that would end it, and a picture
    /// would show a size that is gone a moment later.
    fn rest(&self, window: usize) -> Result<(), String> {
        if !dragged(window) { return Ok(()); }
        let began = Instant::now();
        while dragged(window) {
            if self.stopped.load(Ordering::Relaxed) { return Err("Stopped.".into()); }
            if began.elapsed() > Duration::from_secs(60) { return Err("Nothing was done: the user is moving that window. Look again in a while.".into()); }
            sleep(Duration::from_millis(50));
        }
        // The program draws itself in its new size first.
        sleep(Duration::from_millis(500));
        Ok(())
    }
    /// Waits while the user is actively clicking or typing in the model's window. Only applies to posted messages,
    /// since the real controller's SendInput updates GetLastInputInfo itself.
    fn yield_to_user(&self, window: usize, since: Option<&(usize, Vec<u8>)>) -> Result<bool, String> {
        if !self.work.as_ref().is_some_and(|w| w.way != Way::Real) || !user_using(window, self.own_input) { return Ok(false); }
        let before_wait = self.glance();
        let (began, asked) = (Instant::now(), SystemTime::now());
        while user_using(window, self.own_input) {
            if self.stopped.load(Ordering::Relaxed) { return Err("Stopped.".into()); }
            if spoke(&self.folder).is_some_and(|at| at > asked) { return Ok(true); }
            if began.elapsed() > Duration::from_secs(60) { return Err("Nothing was done: the user is using that window. Look again in a while.".into()); }
            sleep(Duration::from_millis(50));
        }
        if spoke(&self.folder).is_some_and(|at| at > asked) { return Ok(true); }
        let after_wait = self.glance();
        let baseline = since.filter(|b| b.0 == window).unwrap_or(&before_wait);
        Ok(!self.rounds.unchanged(baseline, &after_wait))
    }
    /// Keeps the points of the last picture right when the window has moved since. True if they cannot be, because it has
    /// another size now, or because they belong to a picture of the whole screen.
    fn strayed(&mut self, aims: bool) -> Result<bool, String> {
        let Some((window, old)) = self.seen.as_ref().map(|s| (s.front, s.place)) else { return Ok(false) };
        if self.work.as_ref().is_some_and(|w| w.window != window) || unsafe { IsWindow(window as _) } == 0 || minimized(window) { return Ok(false); }
        self.rest(window)?;
        let now = place(window);
        if (0..4).all(|n| (now[n] - old[n]).abs() <= 3) { return Ok(false); }
        let (by_x, by_y) = (now[0] - old[0], now[1] - old[1]);
        let Some(w) = self.work.as_mut() else { return Ok(aims && front() == window) };
        if (now[2] - old[2]).abs() > 3 || (now[3] - old[3]).abs() > 3 { self.rounds = Rounds::default(); return Ok(true); }
        w.last = w.last.map(|(x, y)| (x + by_x, y + by_y));
        if let Some(s) = self.seen.as_mut() { (s.x, s.y, s.place) = (s.x + by_x as f64, s.y + by_y as f64, now); }
        Ok(false)
    }

    /// Turns a point in the last picture into one on the desktop.
    fn point(&self, a: &Value, x: &str, y: &str) -> Result<Value, String> {
        let s = self.seen.as_ref().ok_or("Look at the screen with see first.")?;
        let (Some(x), Some(y)) = (a[x].as_f64(), a[y].as_f64()) else { return Err(format!("{x} and {y} must be numbers.")) };
        if x < 0.0 || y < 0.0 || x >= s.width || y >= s.height { return Err(format!("That point is outside the picture, which is {} x {}.", s.width, s.height)); }
        let (to_x, to_y) = ((s.x + x * s.scale).round(), (s.y + y * s.scale).round());
        let p = s.place;
        if self.work.is_some() && (to_x < p[0] as f64 || to_y < p[1] as f64 || to_x >= (p[0] + p[2]) as f64 || to_y >= (p[1] + p[3]) as f64) { return Err("That point is in the black edge of the picture, beside your window.".into()); }
        Ok(json!({ "point": { "space": "desktop_px", "x": to_x, "y": to_y } }))
    }

    /// The model names the window it means to type into. Keys that open or switch windows go anywhere.
    fn meant(&self, a: &Value, keys: &[String]) -> Result<(), String> {
        if let Some(w) = &self.work {
            let (meant, mine) = (a["window"].as_str().unwrap_or_default().trim().to_lowercase(), title(w.window));
            if meant.is_empty() || mine.to_lowercase().contains(&meant) || title(keyed(w.window)).to_lowercase().contains(&meant) { return Ok(()); }
            return Err(format!("Nothing was typed. You work in {mine}. For another window, call work_in with its title first."));
        }
        let any = |names: &[&str]| keys.iter().any(|k| names.contains(&k.as_str()));
        // With an arrow, the Windows key changes the window in front, which must not be another one.
        if (any(&["win", "super", "meta", "cmd", "command"]) && !any(&["up", "down", "left", "right"])) || (any(&["alt"]) && any(&["tab"])) { return Ok(()); }
        let (meant, now) = (a["window"].as_str().unwrap_or_default().trim().to_lowercase(), title(front()));
        if meant.is_empty() && self.used == Some(front()) && !minimized(front()) { return Ok(()); }
        if meant.is_empty() { return Err(format!("Nothing was typed. Give part of the window's title as window. The one in front is: {now}.")); }
        // Windows may still call a window the front one after it is minimized.
        if now.to_lowercase().contains(&meant) && !minimized(front()) { return Ok(()); }
        Err(match named(&meant) {
            Some(window) => format!("Nothing was typed. {} is behind {now} and would not come to the front.", title(window)),
            None => format!("Nothing was typed. No open window has \"{meant}\" in its title, so that program is closed or has another title. The window in front is: {now}."),
        })
    }

    /// Brings the window to the front that is meant to get the keys. True if another was there before.
    fn fetch(&self, name: &str, a: &Value) -> bool {
        if self.work.is_some() || name != "type" && name != "press" { return false; }
        let keys = keys(a);
        if self.meant(a, &keys).is_ok() { return false; }
        let meant = a["window"].as_str().unwrap_or_default().trim().to_lowercase();
        !meant.is_empty() && named(&meant).is_some_and(bring)
    }

    /// Puts the window the model last saw in front back there, if Tephra took its place to ask the user.
    fn step_back(&self) {
        let Some(s) = self.seen.as_ref().filter(|_| self.work.is_none()) else { return };
        if s.front == front() || !ours(front()) { return; }
        unsafe { if IsWindow(s.front as _) != 0 { SetForegroundWindow(s.front as _); } }
        sleep(Duration::from_millis(250));
    }

    /// Carries out one action, or the same one several times, and shows what came of it.
    fn act(&mut self, action: Value, times: usize) -> Result<Value, String> {
        let s = self.seen.as_ref().ok_or("Look at the screen with see first.")?;
        // Keys go to the window in front, so it has to be the one the model saw there and the one it means.
        if self.work.is_none() && action["target"]["focused"] == true && s.front != front() {
            let mut now = self.see(None)?;
            now[1]["text"] = json!(format!("Nothing was typed: another window came to the front since you last looked. {}", now[1]["text"].as_str().unwrap_or_default()));
            return Ok(now);
        }
        let note = self.carry(action, times)?;
        let empty = emptied(&title(self.mine()));
        self.show(&(note + empty))
    }
    /// A picture with a remark in front of its text.
    fn show(&mut self, note: &str) -> Result<Value, String> {
        let moving = if std::mem::take(&mut self.moving) { "The screen was still changing when this picture was taken. " } else { "" };
        // The picture of a frozen program looks as if all was well.
        let frozen = if self.work.as_ref().is_some_and(|w| unsafe { IsHungAppWindow(w.window as _) } != 0) { "THIS PROGRAM IS FROZEN: Windows says that it does not respond. Nothing you do there arrives, and what it was just doing, such as saving, may not have happened. Tell the user. " } else { "" };
        let mut now = self.see(None).map_err(|why| format!("{note}{why}"))?;
        now[1]["text"] = json!(format!("{note}{frozen}{moving}{}", now[1]["text"].as_str().unwrap_or_default()));
        Ok(now)
    }

    /// Returns what went wrong, in words, or nothing.
    fn carry(&mut self, action: Value, times: usize) -> Result<String, String> { self.carry_all(&vec![action; times]) }

    /// Several at once cost the controller a single picture of the desktop, which takes it longer than most actions.
    fn carry_all(&mut self, actions: &[Value]) -> Result<String, String> { self.carry_all_wait(actions, true) }
    fn carry_all_wait(&mut self, actions: &[Value], wait: bool) -> Result<String, String> {
        if let [a] = actions { if a["action"] == FILLED { return self.beside(|_| Ok(String::new())); } }
        if let Some(at) = self.stubborn(actions) {
            let list = self.mine_and_popups();
            if ask::press_at(&list, at.0, at.1) {
                if let Some(w) = self.work.as_mut() { (w.last, w.cursor) = (Some(at), false); }
                return self.beside(|_| Ok(String::new()));
            }
        }
        let spot = |a: &Value| Some((a["to"]["point"]["x"].as_f64()? as i32, a["to"]["point"]["y"].as_f64()? as i32));
        if let (Some(w), Some(at)) = (self.work.as_mut(), actions.last().and_then(spot)) { w.last = Some(at); }
        if let Some(w) = self.work.as_mut() { for a in actions { match a["action"].as_str().unwrap_or_default() {
            "drag" => w.cursor = a["from"] == a["to"],
            "move_pointer" | "scroll" => w.cursor = false,
            "hold_key" | "hotkey" if leaves(&a["keys"].as_array().map_or_else(|| vec![a["key"].as_str().unwrap_or_default().to_string()], |k| k.iter().filter_map(Value::as_str).map(String::from).collect())) => w.cursor = false,
            _ => {}
        } } }
        let share = pointer::choice(&self.folder).share;
        // The user may have turned sharing off since.
        if let Some(w) = self.work.as_mut() { w.way = allowed(w.way, share); }
        match self.work.as_ref().map(|w| w.way) { None => self.really(actions), Some(Way::Real) => self.borrowing(actions), Some(_) => self.quietly(actions, wait) }
    }
    /// Waits for a window over the one the model uses, such as the one for saving, and until its field for a `name` has the cursor. Word draws
    /// its own windows, where only the window itself can be told to have it.
    fn window_came(&self, asked: SystemTime, name: bool) -> bool {
        let began = Instant::now();
        let there = || { let w = self.mine(); keyed(w) != w || quiet::class(w) == "#32770" || !popups(w).is_empty() };
        while !there() {
            if began.elapsed() > Duration::from_secs(5) || self.stopped.load(Ordering::Relaxed) || spoke(&self.folder).is_some_and(|at| at > asked) { return false; }
            sleep(Duration::from_millis(30));
        }
        let over = keyed(self.mine());
        let shown = Instant::now();
        while shown.elapsed() < Duration::from_millis(1500) && quiet::focus(over).is_none_or(|f| name && !quiet::class(f).eq_ignore_ascii_case("edit")) { sleep(Duration::from_millis(30)); }
        true
    }
    /// Whether a step is held back because the steps before it led nowhere. In a game the same screen comes back all the time.
    fn circling(&mut self, words: &str) -> bool {
        if self.work.as_ref().is_none_or(|w| w.game) { return false; }
        if spoke(&self.folder).is_some_and(|at| at > self.circles.1) { self.circles.0.forget(); }
        self.circles.1 = SystemTime::now();
        self.circles.0.hold(words)
    }
    /// The window the model uses and what lies over it, such as an open menu or a message.
    fn mine_and_popups(&self) -> Vec<usize> { let w = self.mine(); popups(w).into_iter().chain([w]).collect() }
    /// Where a single click goes in a program that takes only the user's real mouse. Its buttons can often be pressed without any.
    fn stubborn(&self, actions: &[Value]) -> Option<(i32, i32)> {
        let w = self.work.as_ref().filter(|w| !w.game)?;
        let real = self.ways.get(&w.program).copied().unwrap_or_else(|| quiet::guess(w.window)) == Way::Real;
        let [a] = actions else { return None };
        if !real || a["action"] != "drag" || a["from"] != a["to"] || a["button"] != "left" || a["duration_ms"].as_u64().is_some_and(|d| d > PRESS) { return None; }
        Some((a["to"]["point"]["x"].as_f64()? as i32, a["to"]["point"]["y"].as_f64()? as i32))
    }
    /// Does something that needs neither mouse nor keys, and waits until the window has finished showing it.
    fn beside(&mut self, f: impl FnOnce(&mut Self) -> Result<String, String>) -> Result<String, String> {
        self.settle = self.settle.next();
        let (gw, gp) = self.pre_glance.take().unwrap_or_else(|| self.glance());
        self.settle.look(gw, gp, Instant::now());
        let asked = SystemTime::now();
        let said = f(self)?;
        let end = Instant::now();
        while !self.settled(end, asked) { sleep(Duration::from_millis(5)); }
        Ok(said)
    }
    /// A list of what can be used in the window, with points of the last picture.
    fn controls(&mut self, a: &Value) -> Result<Value, String> {
        if self.seen.as_ref().is_none_or(|s| s.front != self.mine()) { self.see(None)?; }
        let list = ask::controls(&self.mine_and_popups());
        if list.is_empty() && !quiet::answers(self.mine()) { return Err(quiet::FROZEN.into()); }
        let s = self.seen.as_ref().ok_or("Look at the screen with see first.")?;
        let find = a["find"].as_str().unwrap_or_default().to_lowercase();
        let mut kinds: Vec<(String, Vec<String>)> = vec![];
        for c in &list {
            let (x, y) = ((c.at.0 as f64 - s.x) / s.scale, (c.at.1 as f64 - s.y) / s.scale);
            if x < 0.0 || y < 0.0 || x >= s.width || y >= s.height || !find.is_empty() && !format!("{} {}", c.kind, c.name).to_lowercase().contains(&find) { continue; }
            let short = |t: &str| if t.chars().count() > 60 { t.chars().take(60).chain("...".chars()).collect::<String>() } else { t.to_string() };
            let mut one = format!("\"{}\" {x:.0},{y:.0}", short(&c.name));
            if let Some(v) = &c.value { one += &format!(" = \"{}\"", short(v)); }
            if c.on { one += " (on)"; }
            if c.off { one += " (switched off)"; }
            match kinds.iter_mut().find(|k| k.0 == c.kind) { Some(k) => k.1.push(one), None => kinds.push((c.kind.clone(), vec![one])) }
        }
        // The user may mean a program by its icon, which is in no window.
        let bar = if find.is_empty() || self.work.is_some() { String::new() } else { windows().into_iter().filter(|w| taskbar(*w)).map(|w| self.on_bar(w, &find)).collect() };
        if kinds.is_empty() && !bar.is_empty() { return Ok(json!([{ "type": "text", "text": bar }])); }
        let text = if kinds.is_empty() { if find.is_empty() { "This program does not tell what is in its window, as most games do not. Use the picture and click.".to_string() } else { format!("Nothing here has \"{find}\" in its name. Call controls without find to see all.") } }
            else { format!("In {}, with the middle of each in the last picture. Use them by name with use_control.\n{}", title(self.mine()), kinds.into_iter().map(|(k, l)| format!("{k}: {}", l.join("; "))).collect::<Vec<_>>().join("\n")) };
        Ok(json!([{ "type": "text", "text": text }]))
    }
    /// Presses or fills something by its name.
    fn use_control(&mut self, a: &Value) -> Result<Value, String> {
        if let Some(name) = a["name"].as_str().filter(|n| n.starts_with(lessons::PICTURE)) { return self.by_picture(name); }
        let mut said = match self.by_name(a, false)? { Ok(said) | Err(said) => said };
        // A chart can grow over cells by its size in the ribbon, too.
        if a["value"].is_string() && said.starts_with("Spinner") { said = self.lies_on(self.mine()) + &said; }
        self.show(&said)
    }
    /// Clicks what looks like a picture from a task the user has shown, for what has no name.
    fn by_picture(&mut self, name: &str) -> Result<Value, String> {
        if self.seen.as_ref().is_none_or(|s| s.front != self.mine()) { self.see(None)?; }
        let Some((program, size, look)) = lessons::picture(&self.folder, name) else { return Err("There is no such picture any more. Look for the place yourself.".into()) };
        // It is looked for like a button that was remembered, but it is not one.
        self.buttons.push(Button { name: name.into(), program, size, looks: vec![look] });
        let found = self.look_for(self.mine(), &[name]).map(|(_, x, y)| (x, y));
        self.buttons.retain(|b| b.name != name);
        let Some((x, y)) = found else { return self.show("Nothing was clicked: what that picture shows is not to be seen here. Look for it in this picture and click it yourself. ") };
        if crate::alone::on(&self.folder, self.who.as_ref()) { return self.show("Nothing was clicked: what that picture shows has no name, and nobody is there to say that it may be clicked. Leave this step to the user, and say at the end that it waits. "); }
        // What it is, the program may know.
        let there = ask::at(self.work.as_ref().map_or_else(|| root(x, y), |w| under(w.window, (x, y))), x, y).and_then(|t| t.split('"').nth(1).map(String::from));
        let at = self.seen.as_ref().map(|s| ((x as f64 - s.x) / s.scale, (y as f64 - s.y) / s.scale));
        if let Some((what, (x, y))) = there.zip(at) { if let Some(why) = self.careful(&json!({ "what": what, "x": x, "y": y })) { return self.show(&why); } }
        let point = json!({ "point": { "space": "desktop_px", "x": x, "y": y } });
        let note = self.carry(json!({ "action": "drag", "from": point, "to": point, "button": "left", "duration_ms": PRESS, "steps": 2 }), 1)?;
        self.show(&if note.is_empty() { "What that picture shows was clicked. ".to_string() } else { note })
    }
    /// What the selected thing in a window hides, in words.
    fn lies_on(&self, window: usize) -> String {
        let (cells, go) = ask::covered(window);
        under_it(&cells, go.map(|n| (n as f64 / self.seen.as_ref().map_or(1.0, |s| s.scale)).ceil() as i32 + 4))
    }
    /// The same without a picture. The inner error is a reason why it was held back, the outer one why it could not be done.
    fn by_name(&mut self, a: &Value, later: bool) -> Result<Result<String, String>, String> {
        if self.seen.as_ref().is_none_or(|s| s.front != self.mine()) { self.see(None)?; }
        let (name, kind, value) = (a["name"].as_str().unwrap_or_default(), a["kind"].as_str().unwrap_or_default(), a["value"].as_str());
        let (mut windows, s) = (self.mine_and_popups(), self.seen.as_ref().ok_or("Look at the screen with see first.")?);
        // While a dialog has to be answered first, nothing in the window below it can be used.
        if windows.len() > 1 && unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(self.mine() as _) } == 0 { let mine = self.mine(); windows.retain(|w| *w != mine); }
        let list = ask::controls(&windows);
        if list.is_empty() && !quiet::answers(self.mine()) { return Err(quiet::FROZEN.into()); }
        if list.is_empty() { return Err("This program does not tell what is in its window. Click at the point instead.".into()); }
        let at = |c: &ask::Control| (((c.at.0 as f64 - s.x) / s.scale).round(), ((c.at.1 as f64 - s.y) / s.scale).round());
        let near = a["x"].as_f64().zip(a["y"].as_f64());
        let mut hits = ask::meant(&list, name, kind);
        // With a window on top, such as one for saving, its Save is meant and not the one below it.
        if let (true, Some(top)) = (hits.len() > 1, windows.first().filter(|w| **w != self.mine()).map(|w| place(*w))) {
            let over: Vec<usize> = hits.iter().copied().filter(|n| { let p = list[*n].at; p.0 >= top[0] && p.1 >= top[1] && p.0 < top[0] + top[2] && p.1 < top[1] + top[3] }).collect();
            if !over.is_empty() { hits = over; }
        }
        // Text goes into the field itself, not into the box around it.
        if value.is_some() && kind.is_empty() && hits.len() > 1 { let edits: Vec<usize> = hits.iter().copied().filter(|n| ["edit", "document"].contains(&list[*n].kind.to_lowercase().as_str())).collect(); if !edits.is_empty() { hits = edits; } }
        if let Some((x, y)) = near { hits.sort_by_key(|n| { let p = at(&list[*n]); ((p.0 - x).hypot(p.1 - y) * 10.0) as i64 }); hits.truncate(1); }
        let c = match hits.as_slice() {
            [] => return Err(format!("There is nothing called \"{name}\" here. Call controls to see what there is.")),
            [one] => list[*one].clone(),
            many => return Err(format!("{} things fit \"{name}\": {}. Give x and y of the one you mean as well.", many.len(), many.iter().take(12).map(|n| { let (c, p) = (&list[*n], at(&list[*n])); format!("{} \"{}\" at {}, {}", c.kind, c.name, p.0, p.1) }).collect::<Vec<_>>().join("; "))),
        };
        let (x, y) = at(&c);
        // By its name a thing can also be pressed through a message that lies over it, which nobody with a mouse could do. What the
        // model has not seen yet is shown first.
        if !later && self.differs(&json!({ "x": x, "y": y })) { return Ok(Err(format!("{} \"{}\" was not used yet: that place looks different from your last picture, perhaps because something lies over it. Look at it now. If it is still right, do it again. ", c.kind, c.name))); }
        // In one go with other steps nothing was looked at in between, and an order was placed through a message that had come over the page.
        if let Some(w) = self.work.as_ref().filter(|w| value.is_none() && !c.name.is_empty() && w.way != Way::Real) {
            let part = under(w.window, c.at);
            // An open menu of the browser is a window of its own, and its items do not tell their names at a point.
            let item = part != w.window && c.kind.eq_ignore_ascii_case("menu item");
            if let Some(over) = Some(part).filter(|p| !item && quiet::class(*p).to_lowercase().contains("chrome")).and_then(|p| ask::reached(p, c.at.0, c.at.1))
                // A switch that is a pixel large lies under its own picture. Only the bare page may be there, no message.
                .filter(|names| covers(names, &c.name) && !(c.size.0 < 3 && names.iter().all(|n| n.trim().is_empty() || title(w.window).contains(n.trim())))) {
                return Ok(Err(format!("{} \"{}\" was not used: something lies over it ({}). Look at it and answer it first. ", c.kind, c.name, over.iter().find(|n| !n.trim().is_empty()).map_or("without a name".into(), |n| format!("\"{}\"", n.chars().take(80).collect::<String>())))));
            }
        }
        if value.is_none() { if let Some(why) = self.careful(&json!({ "what": c.name, "x": x, "y": y })) { return Ok(Err(why)); } }
        self.sent = Some((c.name.clone(), c.at)).filter(|(n, _)| value.is_none() && crate::alone::commits(n));
        if let Some(w) = self.work.as_mut() {
            (w.last, w.by_name, w.cursor) = (Some(c.at), value.is_none(), value.is_some());
            *self.pointer.lock().unwrap_or_else(|e| e.into_inner()) = pointer::Place { window: w.window, at: c.at, game: w.game, moved: Some(Instant::now()), pressed: Some(Instant::now() + Duration::from_millis(60)) };
        }
        // A menu of Windows answers that an item was used and does nothing, unless its program is in front.
        let menu = self.work.as_ref().filter(|w| value.is_none() && w.way != Way::Real).map(|w| under(w.window, c.at)).filter(|m| quiet::class(*m) == "#32768");
        if let (Some(menu), false) = (menu, c.off) {
            let said = self.beside(|_| quiet::pick(menu, c.at, &c.name).map(|_| format!("{} \"{}\" was used. ", c.kind, c.name)))?;
            return Ok(Ok(said));
        }
        let said = self.beside(|_| Ok(match ask::work(&windows, &c, value) {
            ask::Used::Done => match ask::switched(&windows, c.at).filter(|(n, _)| *n == c.name) {
                Some((_, on)) => format!("{} \"{}\" is {} now. ", c.kind, c.name, if on { "ON" } else { "OFF" }),
                None => format!("{} \"{}\" was used. ", c.kind, c.name),
            },
            ask::Used::Holds(v) => format!("{} \"{}\" now holds \"{}\". ", c.kind, c.name, v.chars().take(200).collect::<String>()),
            // A page answers late at times although it has done it. What the switch says then counts.
            ask::Used::Busy => match ask::switched(&windows, c.at).filter(|(n, _)| *n == c.name) {
                Some((_, on)) => format!("{} \"{}\" is {} now. ", c.kind, c.name, if on { "ON" } else { "OFF" }),
                None => format!("{} \"{}\" was used, and the program has not answered yet. ", c.kind, c.name),
            },
            ask::Used::No(why) => return Err(format!("{} \"{}\" was not used. {why}", c.kind, c.name)),
        }))?;
        // With the user's own mouse the window is in front and takes the cursor right away. "Now send" pressed Enter, and it went nowhere.
        let front_one = self.work.as_ref().is_none_or(|w| w.way == Way::Real) && front() == self.mine();
        if value.is_some() && front_one && ["edit", "document"].contains(&c.kind.to_lowercase().as_str()) { ask::focus(self.mine(), c.at.0, c.at.1); }
        // A page gets the text without the cursor, so an Enter after it went nowhere and the message was not sent.
        if let Some(w) = self.work.as_ref().filter(|w| value.is_some() && w.way != Way::Real && keyed(w.window) == w.window && ["edit", "document"].contains(&c.kind.to_lowercase().as_str())) {
            let part = under(w.window, c.at);
            if quiet::class(part).to_lowercase().contains("chrome") { let _ = quiet::click(part, w.way, c.at, "left", 1, Duration::from_millis(PRESS), false, &|| false); sleep(Duration::from_millis(60)); }
        }
        Ok(Ok(said))
    }
    /// With the real mouse and keyboard, through the controller.
    fn really(&mut self, actions: &[Value]) -> Result<String, String> {
        let Some(action) = actions.first() else { return Ok(String::new()) };
        // Windows drops clicks and keys for a program with more rights than ours, and tells nobody.
        let point = action["target"]["point"].as_object().or(action["from"]["point"].as_object()).map(|p| POINT { x: p["x"].as_f64().unwrap_or(0.0) as i32, y: p["y"].as_f64().unwrap_or(0.0) as i32 });
        let owner = owner(point.map_or_else(front, |p| unsafe { WindowFromPoint(p) as usize }));
        if owner != 0 && !crate::admin::is_admin() && crate::admin::runs_as_admin(owner) {
            return Err("Nothing was done: that window runs as administrator, so Windows blocks every click and key from Tephra. The user can turn on \"Run as administrator\" in Tephra's Settings.".into());
        }
        let mut mouse = POINT { x: -1, y: -1 };
        unsafe { GetCursorPos(&mut mouse); }
        let actions = &point_first(actions, (mouse.x, mouse.y))[..];
        // The mouse is put there at once, while the controller still gets ready. A game that stutters needs that time to
        // notice, and would otherwise take the press for the thing the mouse was on before.
        if let (Some("drag"), Some(p)) = (action["action"].as_str(), &point) { unsafe { SetCursorPos(p.x, p.y); } }
        let clicks = actions.iter().filter(|a| a["action"] == "drag").count();
        let line = self.controller()?;
        // Whatever the last action still had to say comes first.
        let mut note = match self.pending.take().map(|p| p.recv().unwrap_or(Err(Fault::Broken("computer control stopped".into())))) {
            Some(answer) => self.outcome(answer).err().map(|why| format!("The action before this one may have failed: {} ", String::from(why))),
            None => None,
        }.unwrap_or_default();
        let kept = self.state.take().filter(|(_, at)| at.elapsed() < FRESH).map(|(id, _)| id);
        let takes = GAP * (actions.len() as u32 - 1) + actions.iter().map(|a| match a["action"].as_str() {
            Some("type_text") => Duration::from_millis(KEY_GAP) * a["text"].as_str().map_or(0, |t| t.chars().count()) as u32,
            Some("drag") => Duration::from_millis(a["duration_ms"].as_u64().unwrap_or(800)),
            Some("hold_key") => Duration::from_millis(a["duration_ms"].as_u64().unwrap_or(HOLD)),
            _ => Duration::ZERO,
        }).sum::<Duration>();
        let mut again = true;
        let asked = SystemTime::now();
        self.settle = self.settle.next();
        let mut state = match kept { Some(id) => id, None => line.picture()? };
        loop {
            let (tell, told) = mpsc::channel();
            let (to, body, began) = (line.clone(), json!({ "state_id": state, "deadline_ms": 120_000, "actions": actions }), Instant::now());
            std::thread::spawn(move || tell.send(to.call("/actions", Some(&body))));
            let mut button = Release::new();
            // A refusal comes at once. Otherwise the action is done by the time the window has settled, and the controller
            // only takes its own picture, which it can finish while the model thinks.
            let answer = loop {
                button.look();
                match told.recv_timeout(Duration::from_millis(15)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return Err("computer control stopped".into()),
                    Ok(answer) => break Some(answer),
                }
                button.look();
                if self.settled(button.end(clicks, began + takes), asked) { break None; }
            };
            match answer.map(|a| self.outcome(a)) {
                None => self.pending = Some(told),
                // The kept picture may be out of date, for example if a window opened since. Nothing was done, so try on a new one.
                Some(Err(Fault::Refused(_))) if again => { again = false; state = line.picture()?; continue; }
                Some(Err(fault)) => note += &format!("It was not carried out: {} ", String::from(fault)),
                // The controller has answered, so the clicks are over, seen or not.
                Some(Ok(())) => {
                    let end = button.last.filter(|_| button.ups >= clicks).unwrap_or(began + takes);
                    while !self.settled(end, asked) { sleep(Duration::from_millis(5)); }
                }
            }
            break;
        }
        // Only a window of the program that was used counts, such as a message it opened, and never Tephra itself.
        let now = front();
        if note.is_empty() && self.used != Some(now) && owner != 0 && self::owner(now) == owner { self.used = (!ours(now)).then_some(now); }
        Ok(note)
    }

    /// Whether the window has finished showing an action that ended at `end`. Stop and a message from the user end the wait.
    fn settled(&mut self, end: Instant, asked: SystemTime) -> bool {
        #[cfg(feature = "trace")]
        crate::trace::mark(crate::trace::Kind::End, end);
        if self.settle.due(Instant::now()) {
            let (window, now) = self.glance();
            self.settle.look(window, now, Instant::now());
        }
        let Some(how) = self.settle.done(end, Instant::now(), settle::limit(self.restless)) else {
            return self.stopped.load(Ordering::Relaxed) || spoke(&self.folder).is_some_and(|at| at > asked);
        };
        #[cfg(feature = "trace")]
        crate::trace::mark(crate::trace::Kind::Picture, Instant::now());
        self.moving = how == settle::End::Moving;
        self.restless = if self.moving { self.restless.saturating_add(1) } else { 0 };
        true
    }

    /// Keeps what a button looks like, both on its own and with the mouse on it, since many change then.
    fn remember(&mut self, name: &str, target: &Value) -> Result<String, String> {
        let scale = self.seen.as_ref().map_or(1.0, |s| s.scale);
        let (wide, high) = ((30.0 * scale) as i32, (14.0 * scale) as i32);
        let at = |k: &str| target["point"][k].as_f64().unwrap_or(0.0) as i32;
        let spot = [at("x") - wide / 2, at("y") - high / 2, wide, high];
        let mut looks = vec![Patch::new(self.cut(spot), wide as usize, high as usize)];
        self.carry(json!({ "action": "move_pointer", "target": target }), 1)?;
        looks.push(Patch::new(self.cut(spot), wide as usize, high as usize));
        let looks: Vec<Patch> = looks.into_iter().flatten().collect();
        if looks.is_empty() { return Ok(format!("{name} was not remembered: there is nothing to recognise at that point. ")); }
        let window = self.work.as_ref().map_or_else(|| unsafe { GetAncestor(WindowFromPoint(POINT { x: at("x"), y: at("y") }), GA_ROOT) as usize }, |w| w.window);
        let (program, [_, _, wide, high]) = (program(window), inside(window));
        self.buttons.retain(|b| b.name != name || b.program != program);
        if self.buttons.len() >= 60 { self.buttons.remove(0); }
        self.buttons.push(Button { name: name.into(), program, size: [wide, high], looks });
        save_buttons(&self.folder, &self.buttons);
        Ok(format!("{name} is remembered. "))
    }

    /// Waits until the window in front changes visibly, and presses the named buttons by itself whenever they show up.
    fn wait(&mut self, seconds: f64, names: &[&str], through: bool) -> Result<Value, String> {
        /// How much of the window has to change within a second, for example by a message that opens.
        const MUCH: f64 = 0.06;
        if !names.is_empty() {
            let program = program(self.mine());
            let known: Vec<&str> = self.buttons.iter().filter(|b| b.program == program).map(|b| b.name.as_str()).collect();
            if let Some(name) = names.iter().find(|n| !known.contains(n)) {
                let known = if known.is_empty() { String::new() } else { format!(" Remembered in this app: {}.", known.join(", ")) };
                return Err(format!("No button is remembered as {name} in the app in front. Click it once with remember.{known}"));
            }
        }
        self.wake()?;
        let limit = Duration::from_secs_f64(seconds.clamp(1.0, 120.0));
        let began = Instant::now();
        let asked = SystemTime::now();
        let first = self.mine();
        let mut seen: Vec<(Instant, Vec<u8>)> = vec![];
        let (mut stirred, mut still): (Option<Instant>, Instant) = (None, Instant::now());
        // A paused game may still blink, but it soon shows only what it has shown before. One that runs shows something new.
        let mut shown = HashSet::new();
        let mut fresh = Instant::now();
        let mut ticking = Ticking::default();
        let (mut news, mut told) = (News::new(960), Instant::now());
        let (mut presses, mut idle, mut last): (Vec<&str>, usize, Option<(i32, i32)>) = (vec![], 0, None);
        let why = loop {
            if self.stopped.load(Ordering::Relaxed) { return Err("Stopped.".into()); }
            if !switch(&self.folder).exists() { return Err(OFF.into()); }
            if began.elapsed() >= limit { break "the time was up"; }
            let (window, now) = self.glance();
            if window != first { break "another window came to the front"; }
            let mut sum = DefaultHasher::new();
            now.hash(&mut sum);
            let looks = sum.finish();
            if shown.insert(looks) { fresh = Instant::now(); }
            // A progress that has run its course is what one waits for, however long the wait was meant to be.
            if names.is_empty() && ticking.look(looks, Instant::now()) { break "what had been changing all along came to a stop"; }
            if spoke(&self.folder).is_some_and(|at| at > asked) { break "the user wrote to you"; }
            if talks(&self.folder) { (told, fresh) = (Instant::now(), Instant::now()); sleep(Duration::from_millis(50)); continue; }
            // A short wait is for something that loads, and over when the screen has come to rest. Long ones are for installs and
            // downloads, which may show nothing new for minutes.
            if names.is_empty() && (!through || seconds <= 30.0) {
                if news.shows(&now, Instant::now()) { told = Instant::now(); }
                if through && told.elapsed() >= Duration::from_secs(5) { break "nothing new had shown for 5 seconds"; }
                if !through && told.elapsed() >= DEAD { break "nothing new had shown for 3 seconds. What still moves was moving all along"; }
            }
            if !names.is_empty() && fresh.elapsed() >= PAUSED { break "nothing new had shown for 8 seconds. The app is probably paused or waits for you, so do not just wait again"; }
            // One that is still moving is pressed only once it has come to rest.
            let found = if names.is_empty() { None } else { self.look_for(window, names) };
            if let Some((name, x, y)) = found {
                if last == Some((x, y)) {
                    let point = json!({ "point": { "space": "desktop_px", "x": x, "y": y } });
                    let note = self.carry(json!({ "action": "drag", "from": point, "to": point, "button": "left", "duration_ms": PRESS, "steps": 2 }), 1)?;
                    if !note.is_empty() { return self.show(&note); }
                    presses.push(name);
                    idle = if change(&now, &self.glance().1) < 0.001 { idle + 1 } else { 0 };
                    if idle == 3 { break "pressing the button changed nothing, so try a key such as enter instead"; }
                    seen.clear();
                    fresh = Instant::now();
                    (stirred, last) = (None, None);
                    continue;
                }
                last = Some((x, y));
                sleep(Duration::from_millis(80));
                continue;
            }
            last = None;
            if seen.last().is_some_and(|(_, p)| change(p, &now) > 0.01) { still = Instant::now(); }
            if stirred.is_none() && seen.iter().any(|(_, p)| change(p, &now) >= MUCH) { stirred = Some(Instant::now()); }
            if let Some(since) = stirred {
                if still.elapsed() >= Duration::from_millis(500) { break "the window changed"; }
                if since.elapsed() >= Duration::from_secs(3) { break "the window keeps changing"; }
            }
            seen.push((Instant::now(), now));
            seen.retain(|(at, _)| at.elapsed() < Duration::from_millis(1100));
            sleep(Duration::from_millis(120));
        };
        self.moving = false;
        if why.starts_with("nothing new") { self.restless = 0; }
        let mut pressed = String::new();
        for name in names {
            let n = presses.iter().filter(|p| p == &name).count();
            if n > 0 { pressed += &format!(" Pressed {name} {n} time{}.", if n == 1 { "" } else { "s" }); }
        }
        self.show(&format!("Waited {:.0} seconds, until {why}.{pressed} ", began.elapsed().as_secs_f64()))
    }

    fn look_for<'a>(&self, window: usize, names: &[&'a str]) -> Option<(&'a str, i32, i32)> {
        let program = program(window);
        let wanted: Vec<_> = names.iter().filter_map(|n| self.buttons.iter().find(|b| b.name == *n && b.program == program).map(|b| (*n, b))).collect();
        if wanted.is_empty() { return None; }
        let at = inside(window);
        let picture = self.cut(at);
        // As it was first, which is also right for an app that keeps its size when its window changes. Then by proportion.
        let exact = wanted.iter().find_map(|(name, b)| b.looks.iter().find_map(|l| l.find(&picture, at[2] as usize, at[3] as usize)).map(|(x, y)| (*name, at[0] + x as i32, at[1] + y as i32)));
        exact.or_else(|| wanted.iter().find_map(|(name, b)| {
            let by = (at[2] as f64 / b.size[0] as f64, at[3] as f64 / b.size[1] as f64);
            if b.size == [at[2], at[3]] || (by.0 / by.1 - 1.0).abs() > 0.05 { return None; }
            // Compared at the smaller of the two sizes, where neither has more detail than the other.
            let found = if by.0 < 1.0 {
                b.looks.iter().filter_map(|l| l.resized(by.0, by.1)).find_map(|l| l.find_like(&picture, at[2] as usize, at[3] as usize))
            } else {
                let small = shrink(&picture, at[2] as usize, at[3] as usize, b.size[0] as usize, b.size[1] as usize);
                b.looks.iter().find_map(|l| l.find_like(&small, b.size[0] as usize, b.size[1] as usize)).map(|(x, y)| ((x as f64 * by.0) as usize, (y as f64 * by.1) as usize))
            };
            found.map(|(x, y)| (*name, at[0] + x as i32, at[1] + y as i32))
        }))
    }

    /// Whether an action was carried out. Keeps the controller's picture from after it for the next one.
    fn outcome(&mut self, answer: Answer) -> Result<(), Fault> {
        let mut done = answer?;
        let id = done["final_successor_state_id"].take();
        self.state = id.is_string().then(|| (id, Instant::now()));
        match outcome_error(&done) {
            None => Ok(()),
            Some(fault) => Err(fault),
        }
    }

    /// Whether a point no longer looks as it did in the last picture, for example because a message covers it.
    fn differs(&self, a: &Value) -> bool {
        let (Some(s), Some(x), Some(y)) = (&self.seen, a["x"].as_f64(), a["y"].as_f64()) else { return false };
        let (wide, high) = (s.width as usize, s.height as usize);
        let now = if self.work.is_some() {
            let at = place(self.mine());
            let Ok(p) = self.framed(at, Frame::around(at)) else { return false };
            p.pixels().flat_map(|p| [p[2], p[1], p[0], 0]).collect()
        } else {
            let Some(at) = screens().get(s.screen).copied() else { return true };
            copy(at, wide as i32, high as i32)
        };
        let (left, top) = ((x as usize).saturating_sub(24).min(wide.saturating_sub(48)), (y as usize).saturating_sub(10).min(high.saturating_sub(20)));
        let part = |p: &[u8]| (top..(top + 20).min(high)).flat_map(|j| p[(j * wide + left) * 4..(j * wide + (left + 48).min(wide)) * 4].to_vec()).collect::<Vec<u8>>();
        change(&part(&s.look), &part(&now)) > 0.5
    }

    /// The dialog that is over the model's window before the next step of a batch, or why that step has to wait for a look at it.
    fn over_it(&self, was: usize, before: &Value, next: &Value, asked: SystemTime) -> Result<usize, String> {
        let Some(window) = self.work.as_ref().map(|w| w.window) else { return Ok(0) };
        let mut now = dialog(window);
        // One that was just answered takes a moment to go. A save would be lost in it.
        if now != 0 && now == was && closes(before) && next["do"] == "press" && whole(&json!(keys(next))) {
            let began = Instant::now();
            while now == was && began.elapsed() < Duration::from_millis(1500) && !self.stopped.load(Ordering::Relaxed) && !unread(spoke(&self.folder), asked) {
                sleep(Duration::from_millis(30));
                now = dialog(window);
            }
            if now == was { return Err(format!("\"{}\" is still open and would have taken these keys. Look at it first. ", title(now))); }
        }
        // What is used by its name cannot go to the wrong window.
        if unforeseen(was, now, before["do"] == "press" && opens(&keys(before)), next["later"] == true || next["do"] == "use") { return Err(format!("a window has opened: \"{}\". Look at it first. ", title(now))); }
        Ok(now)
    }

    /// Several actions the model already knows, one after another, with one picture at the end.
    fn steps(&mut self, list: &[Value]) -> Result<Value, String> {
        if list.is_empty() || list.len() > STEPS { return Err(format!("Give 1 to {STEPS} steps.")); }
        let before = self.seen.as_ref().map(|s| (s.screen, s.width as usize, s.look.clone()));
        let mut last: Option<(f64, f64)> = None;
        let (mut why, mut told) = (String::new(), String::new());
        // Whether a step that went wrong was carried out is not known, so only the ones after it are named as not done.
        let (mut done, mut unsure, mut settled) = (0, 0, true);
        let asked = SystemTime::now();
        let mut over = self.work.as_ref().map_or(0, |w| dialog(w.window));
        let (given, mut list, mut aimed) = (list, list.to_vec(), String::new());
        // Steps that belong together go to the controller at once: a click and what is typed there, or many clicks on one spot.
        while done < list.len() && why.is_empty() {
            if self.stopped.load(Ordering::Relaxed) { return Err("Stopped.".into()); }
            if !switch(&self.folder).exists() { return Err(OFF.into()); }
            let quiet = self.hush();
            if unread(spoke(&self.folder), asked) { why = "the user wrote to you. ".into(); break; }
            if !quiet { why = "the user is talking to you. Call wait with 60 seconds, it ends as soon as they are done. ".into(); break; }
            if self.strayed(true)? { why = "the window was moved or has another size now. ".into(); break; }
            if let Some(window) = self.work.as_ref().filter(|w| w.way != Way::Real).map(|w| w.window) {
                if self.yield_to_user(window, (done == 0).then_some(self.last_glance.as_ref()).flatten())? { why = "the user was using this window. ".into(); break; }
            }
            if done > 0 { match self.over_it(over, &list[done - 1], &list[done], asked) { Ok(now) => over = now, Err(held) => { why = held; break; } } }
            if let Some(wish) = sound_of(&list[done]) {
                match self.sound(&[wish]) { Ok(said) => { told = said; done += 1; last = None; continue; } Err(e) => { why = format!("{e} "); break; } }
            }
            // Each click is brought onto what it names, as the window is now. The same click again goes along.
            if list[done]["do"] == "click" && !(done > 0 && repeats(&given[done - 1], &given[done]) && list[done] != given[done]) {
                match self.on_it(&given[done]) {
                    Ok((to, said)) => { aimed += &said; let n = given[done..].iter().take_while(|g| **g == given[done]).count(); for s in &mut list[done..done + n] { *s = to.clone(); } }
                    Err(held) => { why = held; break; }
                }
            }
            if let Some(held) = list[done]["do"].as_str().filter(|d| ["click", "press"].contains(d)).and_then(|_| self.careful(&list[done])) { why = held; break; }
            if let Some(text) = self.missing(&list[..=done]) {
                why = format!("the text \"{text}\" is in no field of this window, so the click before it has probably missed its field. Look where the fields are now and type it again. ");
                break;
            }
            if list[done]["do"] == "use" {
                // What an earlier step of this batch changed, such as a menu it opened, is no surprise.
                let a = &list[done];
                let named = json!({ "name": a["name"].as_str().or(a["what"].as_str()), "kind": a["kind"], "value": a["text"].as_str().or(a["value"].as_str()), "x": a["x"], "y": a["y"] });
                match self.by_name(&named, a["later"] == true || done > 0) { Ok(Ok(_)) => { done += 1; last = None; settled = true; continue; } Ok(Err(held)) => { why = held; break; } Err(e) => { why = format!("{e} "); break; } }
            }
            if done > 0 && list[done]["do"] == "type" && list[done - 1]["do"] == "press" && (asks(&keys(&list[done - 1])) || finds(&keys(&list[done - 1]), &quiet::class(self.mine()))) {
                if !self.window_came(asked, asks(&keys(&list[done - 1]))) {
                    why = "no window for the text has opened after those keys, so the text would have gone into the document. Look what there is now. ".into();
                    break;
                }
                over = self.work.as_ref().map_or(0, |w| dialog(w.window));
            }
            let (mut group, mut size, mut note) = (vec![], 0, String::new());
            let mut ends = vec![];
            for a in &list[done..] {
                let at = a["x"].as_f64().zip(a["y"].as_f64());
                // The mouse changes how a button looks, so the spot it was just used on is not compared.
                let near = at.zip(last).is_some_and(|((x, y), (p, q))| (x - p).abs() < 40.0 && (y - q).abs() < 40.0);
                // The same once more, such as ten clicks on a plus, has nothing new to wait for, whatever the model says.
                let again = done + size > 0 && repeats(&list[done + size - 1], a);
                if size > 0 && ["click", "press"].iter().any(|d| a["do"] == *d) && (crate::alone::on(&self.folder, self.who.as_ref()) || !again && self.waits_for(a)) { break; }
                // Each click that names something is looked at before it is done: the second of two was a few pixels too high as well.
                if size > 0 && a["do"] == "click" && !again && a["what"].as_str().is_some_and(|w| !w.trim().is_empty()) && self.work.as_ref().is_none_or(|w| !w.game) { break; }
                if a["do"] == "use" || sound_of(a).is_some() { break; }
                // What is typed after such keys is meant for the window they open, which takes a moment to come.
                if size > 0 && ["type", "press"].iter().any(|d| a["do"] == *d) && list[done + size - 1]["do"] == "press" && opens(&keys(&list[done + size - 1])) { break; }
                // Keys after the one that answers a dialog are meant for the window below, once it is gone.
                if size > 0 && over != 0 && ["type", "press"].iter().any(|d| a["do"] == *d) && list[done + size - 1]["do"] == "press" && closes(&list[done + size - 1]) { break; }
                // Selecting what is in a field comes after the click into it, not while that still waits its turn.
                if size > 0 && a["do"] == "type" && a["replace"] == true { break; }
                if size > 0 && ((at.is_some() && !near) || (a["later"] == true && !again) || !a["remember"].is_null()) { break; }
                if check_step(done + size, a, near) && self.differs(a) { why = "what is there looks different from your last picture (use later: true if an earlier step makes it show up or change). ".into(); break; }
                let what = a["do"].as_str().unwrap_or_default();
                if size == 0 && self.fetch(what, a) { why = FETCHED.into(); break; }
                match self.plan(what, a) {
                    Ok((action, times, said)) => { group.extend(vec![action; times]); ends.push(group.len()); note += &said; size += 1; }
                    // Perhaps the steps before it still have to bring its window to the front.
                    Err(_) if size > 0 => break,
                    Err(e) => { why = format!("{e} "); break; }
                }
                last = at.or(last);
            }
            if size == 0 { break; }
            let wait_now = settle_after_chunk(&list, done + size);
            self.carried = None;
            match self.carry_all_wait(&group, wait_now) {
                Ok(fault) if fault.is_empty() => { done += size; settled = wait_now; }
                Ok(fault) => {
                    // What was carried out before the user cut in is known, so the model can go on from there.
                    match self.carried.take() { Some(n) => done += ends.iter().filter(|e| **e <= n).count(), None => unsure = size }
                    if fault.contains(PARTLY) { unsure = 1; }
                    (why, settled) = (fault, wait_now);
                }
                Err(e) => why = format!("{e} "),
            }
        }
        if !settled && done > 0 && self.work.as_ref().is_some_and(|w| w.way != Way::Real) {
            self.settle = self.settle.next();
            let (gw, gp) = self.glance();
            self.settle.look(gw, gp, Instant::now());
            let (end, asked) = (Instant::now(), SystemTime::now());
            while !self.settled(end, asked) { sleep(Duration::from_millis(5)); }
        }
        if list[..done].last().is_some_and(|a| a["do"] == "click" && crate::alone::commits(a["what"].as_str().unwrap_or_default())) { self.sent = Some((String::new(), (0, 0))); }
        let note = if done == list.len() { format!("All {done} steps done. ") } else { format!("Did {done} of {} steps, then stopped at step {}: {why}{}", list.len(), done + 1, not_done(&list[done + unsure..])) };
        let note = aimed + &note + &told;
        let note = match list[..done].last() { Some(a) if a["do"] == "type" => note + &self.arrived(a, None), _ => note };
        let mut now = self.show(&note)?;
        // What each click did, for a model that cannot tell it from the picture. What only showed up later was not in the last one.
        let clicks: Vec<_> = list[..done].iter().filter(|a| a["do"] == "click" && a["later"] != true)
            .filter_map(|a| a["x"].as_f64().zip(a["y"].as_f64())).collect();
        if let (Some((screen, wide, look)), Some(s)) = (before, &self.seen) {
            if screen == s.screen && wide == s.width as usize {
                now[1]["text"] = json!(now[1]["text"].as_str().unwrap_or_default().replacen(&note, &(note.clone() + &spots::report(&look, &s.look, wide, &clicks)), 1));
            }
        }
        Ok(now)
    }

    /// Two clicks on one spot that change nothing are enough to say so. Keys often do what a click there does not.
    fn dulled(&mut self, a: &Value, before: &(usize, Vec<u8>), after: &(usize, Vec<u8>), answered: bool) -> &'static str {
        let (x, y) = (a["x"].as_f64().unwrap_or(0.0), a["y"].as_f64().unwrap_or(0.0));
        let same = after.0 == before.0
            && (change(&before.1, &after.1) < 0.01 || (!answered && self.rounds.unchanged(before, after)));
        let near = (x - self.dull.0).abs() < 60.0 && (y - self.dull.1).abs() < 40.0;
        self.dull = (x, y, if !same { 0 } else if near { self.dull.2 + 1 } else { 1 });
        if self.dull.2 < 2 { "" } else { "Clicking here has changed almost nothing, more than once. " }
    }

    fn answered(&self, a: &Value, before: &(usize, Vec<u8>), now: &(usize, Vec<u8>)) -> bool {
        let Some((x, y)) = a["x"].as_f64().zip(a["y"].as_f64()) else { return true };
        let ((window, then), r) = (before, place(before.0));
        let at = self.seen.as_ref().map(|s| ((s.x + x * s.scale - r[0] as f64) / r[2] as f64, (s.y + y * s.scale - r[1] as f64) / r[3] as f64));
        now.0 != *window || at.is_none_or(|at| closeup::answered(then, &now.1, 960, at))
    }
    fn tried(&mut self, a: &Value, answered: bool) -> bool {
        a["x"].as_f64().zip(a["y"].as_f64()).is_some_and(|(x, y)| self.tries.stuck(x, y, answered))
    }
    /// Adds a close-up of the last point to the picture, for a model that keeps missing a small button there.
    fn closer(&self, done: Value, stuck: bool, a: &Value) -> Result<Value, String> {
        let (Some(x), Some(y), true) = (a["x"].as_f64(), a["y"].as_f64(), stuck) else { return Ok(done) };
        self.near(done, x, y, true)
    }
    /// Adds a close-up of a point, with a cross on it if it was clicked.
    fn near(&self, mut done: Value, x: f64, y: f64, clicked: bool) -> Result<Value, String> {
        let Some(s) = &self.seen else { return Ok(done) };
        let (wide, high) = closeup::SHOWS;
        let (left, top) = ((x - wide / 2.0).min(s.width - wide).max(0.0).round(), (y - high / 2.0).min(s.height - high).max(0.0).round());
        let real = |n: f64| (n * s.scale).round() as i32;
        let mut near = self.photo([s.x as i32 + real(left), s.y as i32 + real(top), real(wide), real(high)], s.scale / closeup::LARGER)?;
        closeup::rule(&mut near, left, top);
        if clicked { closeup::cross(&mut near, x - left, y - top); }
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&near).map_err(text)?;
        let list = done.as_array_mut().ok_or("the picture is missing")?;
        list.push(json!({ "type": "image", "mimeType": "image/jpeg", "data": BASE64_STANDARD.encode(jpeg) }));
        list.push(json!({ "type": "text", "text": if clicked { format!("The second picture {CLOSE_UP} your last click, {} times as large. The cross marks the point that was clicked. The numbers on its edges are the ones of the first picture, so the right place of a thing can be read from them. If the cross is already on what you meant to click, something else is stopping it, such as a limit, a prerequisite, or another control being needed.", closeup::LARGER) }
            else { format!("The second picture {CLOSE_UP} what these keys changed, {} times as large. The numbers on its edges are the ones of the first picture.", closeup::LARGER) } }));
        Ok(done)
    }

    fn run(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        self.keep_watch();
        *self.used_at.lock().unwrap_or_else(|e| e.into_inner()) = (Some(SystemTime::now()), self.mine());
        // The user may turn its own mouse off while it works. It then sees the screen again, and not that window.
        if self.work.is_some() && !pointer::choice(&self.folder).own {
            (self.work, self.seen, self.last_glance, self.lingering) = (None, None, None, None);
            *self.pointer.lock().unwrap_or_else(|e| e.into_inner()) = Default::default();
        }
        // It is over once the user took the window back, or the model goes elsewhere.
        let window = self.work.as_ref().map(|w| w.window);
        if ["window", "work_in"].contains(&name) || !a["screen"].is_null() || self.lingering.as_ref().is_some_and(|l| !l.alive() || Some(l.window) != window) { self.lingering = None; }
        let quiet = ["see", "wait", "wait_and_press", "work_in", "point_out", "controls"].contains(&name) || self.hush();
        let seen_at = heard(&self.folder).map_or(self.told, |h| h.max(self.told));
        let turned = name != "see" && unread(spoke(&self.folder), seen_at);
        if name == "click" && !turned && quiet && crate::alone::commits(a["what"].as_str().unwrap_or_default()) { self.sent = Some((String::new(), (0, 0))); }
        let done = if turned { self.show(UNREAD) } else if !quiet { self.show(TALKING) }
            // Sound shows in no window, so there is no picture to take.
            else if let Some(wishes) = sounds(name, a) { self.sound(&wishes).map(|said| json!([{ "type": "text", "text": said }])) } else {
                let own = self.own_names(name, a);
                let done = self.kept(name, a);
                match own { Some(names) => by_tool(name, names, done), None => done }
            };
        let done = self.remind(name, a, turned || !quiet, done);
        self.told = SystemTime::now();
        self.resting = None;
        if self.work.is_none() { self.lingering = None; }
        self.lie();
        if let Some((orig, placed)) = self.restore_cursor.take() { quiet::restore_cursor(orig, placed); }
        self.keep_watch();
        *self.used_at.lock().unwrap_or_else(|e| e.into_inner()) = (Some(SystemTime::now()), self.mine());
        done
    }
    /// Changes the volume or presses a key for music, whatever window is in front.
    fn sound(&mut self, wishes: &[sound::Wish]) -> Result<String, String> {
        if let Some(why) = sound::of_the_voice(wishes, pointer::choice(&self.folder).talks, self.louder.map(|at| at.elapsed())) { self.louder = Some(Instant::now()); return Ok(why.into()); }
        let said = sound::carry(&mut sound::Real, wishes);
        // Such a key is no sign of the user.
        if wishes.iter().any(|w| matches!(w, sound::Wish::Key(..))) { self.own_input = quiet::last_input_time(); }
        said
    }
    /// Waits while the user is talking. False if they still are after a while.
    fn hush(&self) -> bool {
        let began = Instant::now();
        while talks(&self.folder) && !unread(spoke(&self.folder), heard(&self.folder).map_or(self.told, |h| h.max(self.told))) && !self.stopped.load(Ordering::Relaxed) {
            if began.elapsed() >= HEARS { return false; }
            sleep(Duration::from_millis(20));
        }
        true
    }
    /// Presses keys again on the real keyboard, where a game did not take them otherwise. Only the ones that move something, as
    /// pressing others twice may do a thing twice, and only while its window is in front and the user's hands rest.
    fn really_press(&mut self, keys: &[(String, u64)]) -> Result<bool, String> {
        let Some((window, true)) = self.work.as_ref().filter(|w| w.way != Way::Real).map(|w| (w.window, w.game)) else { return Ok(false) };
        if keys.is_empty() || keys.iter().any(|(k, _)| !MOVES.contains(&k.as_str())) { return Ok(false); }
        // The shield was no help, so the window itself comes to the front again, if it was in front to begin with.
        self.lingering = None;
        let began = Instant::now();
        while front() != window && began.elapsed() < Duration::from_millis(200) { sleep(Duration::from_millis(10)); }
        if front() != window || user_idle_ms(self.own_input) < RESTS { return Ok(false); }
        let asked = SystemTime::now();
        for (key, hold) in keys {
            let done = quiet::front_press(window, key, Duration::from_millis(*hold), &|| talks(&self.folder) || self.stopped.load(Ordering::Relaxed) || spoke(&self.folder).is_some_and(|at| at > asked));
            match done { Ok(tick) => self.own_input = tick, Err(_) => return Ok(false) }
            sleep(APART);
        }
        Ok(true)
    }
    /// Says what keys changed in the model's window where that is little, with a close-up in a game.
    fn keyed(&mut self, mut done: Value, before: &(usize, Vec<u8>), keys: &[(String, u64)]) -> Result<Value, String> {
        let (Some(wide), Some(game)) = (self.seen.as_ref().map(|s| (s.width, s.height)), self.work.as_ref().map(|w| w.game)) else { return Ok(done) };
        // Keys that were never pressed changed nothing for another reason, which is said already.
        if done[1]["text"].as_str().is_some_and(|t| t.contains("not carried out")) { return Ok(done); }
        // What the last key changed is drawn a moment later, and would pass for something that moves by itself. The wait before the
        // picture has seen to that, and what it saw since tells what moves by itself.
        let rested: Vec<Vec<u8>> = self.settle.rested().cloned().collect();
        if rested.len() < 3 { sleep(Duration::from_millis(120)); }
        let mut now = self.glance();
        if now.0 != before.0 { return Ok(done); }
        let first = now.clone();
        if self.stirs.effect(&before.1, &first.1, 960).is_none() { self.stirs.forget(); return Ok(done); }
        // What moves by itself has to be known first.
        if rested.len() >= 3 { for w in rested.windows(2) { self.stirs.watch(now.0, &w[1], &w[0], 960); } }
        while !self.stirs.knows(now.0) {
            sleep(Duration::from_millis(70));
            let next = self.glance();
            self.stirs.watch(now.0, &now.1, &next.1, 960);
            now = next;
        }
        let Some(mut places) = self.stirs.effect(&before.1, &first.1, 960) else { return Ok(done) };
        let (went, program) = (std::mem::take(&mut self.pressed), self.work.as_ref().map(|w| w.program.clone()).unwrap_or_default());
        if went && !places.is_empty() && !self.bare.contains(&program) { self.hard.insert(program.clone()); }
        // Where the real keyboard is known to work, the keys are not pressed a second time.
        if places.is_empty() && !(went && (self.hard.contains(&program) || self.bare.contains(&program))) && self.really_press(keys)? {
            let now = self.glance();
            done = self.show("")?;
            places = self.stirs.effect(&before.1, &now.1, 960).unwrap_or_default();
            if !places.is_empty() { self.bare.insert(program); }
        }
        let on = |p: &[usize; 4]| (p[0] as f64 * wide.0 / 960.0, p[1] as f64 * wide.1 / 540.0);
        let said = match places.len() {
            0 => "Apart from what moves by itself, nothing that stands out changed after these keys. They may do nothing here, move something too little to see, so that they have to be held, or be at a limit: the other direction tells. ".to_string(),
            1..=4 => format!("Apart from what moves by itself, only this changed after these keys: what is around {}. ", places.iter().map(|p| { let (x, y) = on(p); format!("({x:.0}, {y:.0})") }).collect::<Vec<_>>().join(", ")),
            _ => return Ok(done),
        };
        done[1]["text"] = json!(said + done[1]["text"].as_str().unwrap_or_default());
        match places.as_slice() { [one] if game => { let (x, y) = on(one); self.near(done, x, y, false) } _ => Ok(done) }
    }
    /// Leaves the model's mouse where its last action was.
    fn lie(&self) {
        let (Some(l), Some(w)) = (&self.lingering, &self.work) else { return };
        l.rests(w.last.map(|at| (under(w.window, at), at)));
    }
    fn keep_watch(&self) { *self.watched.lock().unwrap_or_else(|e| e.into_inner()) = (self.work.as_ref().map_or(0, |w| w.window), Some(Instant::now())); }
    /// Whether a click is one that the user gets a moment to stop. In a game every other button would be one.
    fn waits_for(&self, a: &Value) -> bool {
        let what = a["what"].as_str().unwrap_or_default();
        let risky = match a["keys"].as_str().filter(|_| a["x"].is_null()) { Some(keys) => draw::risky_keys(keys, what), None => draw::risky(what) };
        risky && self.work.as_ref().is_none_or(|w| !w.game) && pointer::choice(&self.folder).careful
    }
    /// A click that would hit another cell than the one it names. What is typed next would take the place of what that one holds. Ok(true) if it
    /// is the right one. Said as often as it happens: the same batch sent again would do the same harm.
    fn other_cell(&self, what: &str, window: usize, (x, y): (i32, i32)) -> Result<bool, String> {
        let Some((named, place)) = crate::cell::named(what).and_then(|n| Some((crate::cell::address(&n)?, n))) else { return Ok(false) };
        if under(window, (x, y)) != window { return Ok(false); }
        // None if something else is there, such as a button or the head of a row, or if it does not answer.
        let Some((here, there)) = (if calc(window) { ask::calc(window, x, y, named) } else { ask::excel(window, x, y, named) }) else { return Ok(false) };
        if here.name.is_empty() || crate::cell::fits(&place, &here.name, &here.holds) || there.as_ref().is_some_and(|c| c.has(x, y)) { return Ok(true); }
        let Some(s) = &self.seen else { return Ok(false) };
        let holds = here.holds.trim().chars().take(40).collect::<String>();
        let to = there.map_or_else(|| format!("{place} is not to be seen where it can be clicked: put it into the Name Box and press enter. "),
            |c| format!("{place} is at {:.0}, {:.0}. Click there. ", ((c.at[0] + c.at[2]) as f64 / 2.0 - s.x) / s.scale, ((c.at[1] + c.at[3]) as f64 / 2.0 - s.y) / s.scale));
        Err(format!("It was not clicked: at that point is cell {}{}, and {to}If you do mean {}, say so in what. ", here.name, if holds.is_empty() { String::new() } else { format!(" (\"{holds}\")") }, here.name))
    }
    /// Shows the user what is about to be clicked and gives them a moment to stop it, by a word or with Esc. Says why if they did.
    /// A click that would hit another thing than the one it names, while that one is elsewhere in the window: "Browse" was meant and "Close"
    /// was hit, which closed the user's workbook. Said once for a point. If the model clicks it again, it means it.
    fn mistaken(&mut self, a: &Value) -> Option<String> {
        let what = a["what"].as_str().filter(|w| !w.trim().is_empty())?.to_string();
        if self.work.as_ref().is_some_and(|w| w.game) { return None; }
        let p = self.point(a, "x", "y").ok()?;
        let (x, y) = (p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32);
        let again = self.mixed.take() == Some((x, y));
        let window = self.work.as_ref().map_or_else(|| root(x, y), |w| w.window);
        // While it is minimized, places in it cannot be told, and it is opened only by the click itself.
        if minimized(window) { return None; }
        if self.found.take() == Some((x, y)) { return None; }
        match self.other_cell(&what, window, (x, y)) { Ok(true) => return None, Err(why) => return Some(why), Ok(false) => {} }
        if again { return None; }
        let found = ask::at(if self.work.is_some() { under(window, (x, y)) } else { window }, x, y)?;
        // The page or a part of the window that holds others is no wrong button.
        if ["document", "pane", "window", "group"].iter().any(|k| found.starts_with(k)) { return None; }
        let there = found.split('"').nth(1).map(String::from)?;
        if related(&what, &there) { return None; }
        let s = self.seen.as_ref()?;
        let (sx, sy, scale) = (s.x, s.y, s.scale);
        let list = ask::controls(&popups(window).into_iter().chain([window]).collect::<Vec<_>>());
        let meant = intended(&what, &list, (x, y))?;
        let (c, at) = (&list[meant], list[meant].at);
        self.mixed = Some((x, y));
        Some(format!("It was not clicked: at that point is \"{}\", and \"{}\" is at {:.0}, {:.0}. Click there, or use_control with its name. If you do mean \"{}\", do the same click again. ",
            there.chars().take(60).collect::<String>(), c.name, (at.0 as f64 - sx) / scale, (at.1 as f64 - sy) / scale, there.chars().take(60).collect::<String>()))
    }
    /// Deleting many files at once waits for the user's yes. The model had asked, took half a sentence about something else for the answer, and
    /// went on while they said "wait".
    fn many_files(&mut self, a: &Value) -> Option<String> {
        let deletes = match a["keys"].as_str().filter(|_| a["x"].is_null()) {
            Some(k) => { let k = quiet::keys_in(k); k.last().is_some_and(|l| ["delete", "del"].contains(&l.as_str()) || l == "d" && k.len() == 2 && k[0] == "ctrl") }
            None => a["what"].as_str().is_some_and(|w| w.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["delete", "deletes"].contains(&w))),
        };
        let window = self.mine();
        if !deletes || !["CabinetWClass", "Progman", "WorkerW"].contains(&quiet::class(window).as_str()) { return None; }
        let count = ask::chosen(window);
        if count.is_some_and(|n| n <= FEW) { return None; }
        let file = self.folder.with_file_name("said");
        let at = fs::metadata(&file).and_then(|m| m.modified()).ok();
        if let Some(asked) = self.deleting { if at.is_some_and(|at| at > asked) && asked.elapsed().is_ok_and(|e| e < Duration::from_secs(180)) && agrees(&fs::read_to_string(&file).unwrap_or_default()) { self.deleting = None; return None; } }
        self.deleting = Some(SystemTime::now());
        let many = count.map_or("Many files may be".to_string(), |n| format!("{n} files are"));
        Some(format!("Nothing was deleted: {many} selected here. Ask the user now, in one short sentence with that number, whether all of them are to be deleted, and end your turn. Only a clear yes that they say after that counts. If they meant something else, such as closing the window, do that. "))
    }
    /// What cannot be taken back waits if the last words of the user hold back or break off (doubt.rs). Their next clear words let it go on.
    fn in_doubt(&self, a: &Value, pressed: Option<&str>) -> Option<String> {
        let what = a["what"].as_str().unwrap_or_default();
        let risky = crate::doubt::loses(what) || match pressed { Some(keys) => draw::risky_keys(keys, what), None => draw::risky(what) };
        if !risky || self.work.as_ref().is_some_and(|w| w.game) || crate::alone::on(&self.folder, self.who.as_ref()) { return None; }
        let file = self.folder.with_file_name("said");
        if fs::metadata(&file).and_then(|m| m.modified()).ok()?.elapsed().ok()? > crate::doubt::FRESH { return None; }
        let said = fs::read_to_string(&file).ok()?;
        let why = crate::doubt::unclear(&said)?;
        Some(format!("Nothing was done: this cannot be taken back, and the user's last words {why}: \"{}\". Ask them in one short sentence what is to happen, and end your turn. If they named something else, do that. ", said.trim().chars().take(120).collect::<String>()))
    }
    fn careful(&mut self, a: &Value) -> Option<String> {
        const MOMENT: Duration = Duration::from_millis(2500);
        if let Some(why) = self.many_files(a) { return Some(why); }
        // A click with Ctrl has keys as well, and is still a click.
        let pressed = a["keys"].as_str().filter(|_| a["x"].is_null());
        if let Some(why) = self.in_doubt(a, pressed) { return Some(why); }
        if pressed.is_none() { if let Some(why) = self.mistaken(a) { return Some(why); } }
        if crate::alone::on(&self.folder, self.who.as_ref()) {
            // The name the program itself gives, where there is one: the model may call a Send button something else.
            let at = self.point(a, "x", "y").ok().and_then(|p| Some((p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32))).filter(|_| pressed.is_none());
            let there = at.and_then(|(x, y)| ask::at(self.work.as_ref().map_or_else(|| root(x, y), |w| under(w.window, (x, y))), x, y));
            if let Some(why) = crate::alone::refuses(a, there.as_deref()) { return Some(why); }
        }
        if !self.waits_for(a) { return None; }
        let keys = pressed;
        let what: String = a["what"].as_str().filter(|w| !w.is_empty()).or(keys).unwrap_or_default().chars().take(34).collect();
        // A key has no place of its own: the words then stand in the lower part of the window that gets it.
        let at = if keys.is_some() {
            let [left, top, wide, high] = place(self.work.as_ref().map_or_else(front, |w| w.window));
            (left + wide / 2, top + high * 3 / 4)
        } else { self.point(a, "x", "y").ok().and_then(|p| Some((p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32)))? };
        let it = if keys.is_some() { "The key was not pressed" } else { "It was not clicked" };
        self.draw(vec![draw::Mark { at, size: (68, 68), words: format!("{what}: say stop or press Esc") }], MOMENT);
        let (began, asked) = (Instant::now(), SystemTime::now());
        let mut heard = false;
        while began.elapsed() < MOMENT || talks(&self.folder) && began.elapsed() < HEARS {
            heard |= talks(&self.folder);
            if self.stopped.load(Ordering::Relaxed) { break; }
            if unread(spoke(&self.folder), asked) { self.draw(vec![], Duration::ZERO); return Some(format!("{it}: the user wrote to you in the moment before. Read that first. ")); }
            if unsafe { GetAsyncKeyState(VK_ESCAPE as i32) } < 0 { self.draw(vec![], Duration::ZERO); return Some(format!("{it}: the user stopped it with Esc. Do not try it again unless they say so. ")); }
            sleep(Duration::from_millis(20));
        }
        self.draw(vec![], Duration::ZERO);
        // Words that were not for the model, such as a cough, do not stop it, but longer ones are waited for with a tool.
        if heard && talks(&self.folder) { return Some(format!("{it}. {TALKING}")); }
        None
    }
    fn draw(&self, marks: Vec<draw::Mark>, time: Duration) { *self.marks.lock().unwrap_or_else(|e| e.into_inner()) = (!marks.is_empty()).then(|| (Instant::now() + time, marks)); }
    /// Draws rings with words on the user's screen.
    fn point_out(&mut self, a: &Value) -> Result<Value, String> {
        let list = a["marks"].as_array().map_or(&[][..], |l| l);
        let scale = self.seen.as_ref().ok_or("Look at the screen with see first.")?.scale;
        let mut marks = vec![];
        for m in list.iter().take(draw::MOST) {
            let p = self.point(m, "x", "y")?;
            let real = |k: &str| m[k].as_f64().map(|n| (n * scale).round() as i32);
            let at = (p["point"]["x"].as_f64().unwrap_or_default() as i32, p["point"]["y"].as_f64().unwrap_or_default() as i32);
            let size = match (real("width"), real("height")) { (None, None) => (68, 68), (w, h) => (w.or(h).unwrap_or(68).clamp(16, 4000), h.or(w).unwrap_or(68).clamp(16, 4000)) };
            marks.push(draw::Mark { at, size, words: m["text"].as_str().unwrap_or_default().to_string() });
        }
        let seconds = a["seconds"].as_f64().unwrap_or(8.0).clamp(1.0, 60.0);
        let said = if marks.is_empty() { "What you had drawn is gone. ".to_string() } else { format!("{} shown on the user's screen for {seconds:.0} seconds. Your own pictures do not show it. ", if marks.len() == 1 { "The mark is".into() } else { format!("{} marks are", marks.len()) }) };
        self.draw(marks, Duration::from_secs_f64(seconds));
        self.show(&said)
    }
    /// Watches the model's window while something is done in it, for a model that takes clips.
    fn watch(&self) -> Option<clip::Watching> {
        let window = self.work.as_ref().map(|w| w.window).filter(|_| clip::allowed(&self.folder))?;
        Some(clip::Watching::begin(move || shown(window).map_or_else(|_| vec![0; 960 * 540 * 4], |(p, wide, high)| thin(&p, wide as usize, high as usize, 960, 540))))
    }
    /// Carries it out, and has a copy kept of the file in the window from before. The looking up is done beside it, and what comes too late for
    /// a copy is told when it is undone. In games and browsers, and with the copies switched off, nothing is looked up.
    fn kept(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        let acts = ["click", "type", "press", "drag", "steps", "use_control", "wait_and_press"].contains(&name);
        let looks = ["see", "work_in", "window", "controls"].contains(&name);
        let on = (acts || looks) && self.who.is_some() && self.work.as_ref().is_none_or(|w| !w.game) && keep::Store::own().is_some_and(|s| !s.off());
        if !on { return self.run_it(name, a); }
        if self.keeper.is_none() { self.keeper = keep::Store::own().map(keep::Keeper::new); }
        if looks {
            let done = self.run_it(name, a);
            // By its first click the file of this window is known.
            if let (Some(k), Some(w)) = (&self.keeper, self.work.as_ref().filter(|w| !w.game && held::may(&w.program))) { k.look(w.window, w.program.clone()); }
            return done;
        }
        let window = self.work.as_ref().map(|w| w.window).or_else(|| self.aimed(name, a)).unwrap_or_else(front);
        let program = program(window);
        let (wrote, gone) = did(name, a);
        let (also, names) = typed(name, a, || dialog(window) != 0);
        let may = held::may(&program);
        let Some(who) = self.who.clone().filter(|_| may || !gone.is_empty() || !also.is_empty()) else { return self.run_it(name, a) };
        let mut deed = keep::Deed { who, window, title: title(window), program, since: keep::now(), wrote, gone: vec![], also, names: if may { names } else { vec![] } };
        if may || !deed.also.is_empty() { if let Some(k) = &self.keeper { k.before(deed.clone()); } }
        let done = self.run_it(name, a);
        deed.gone = went(name, a, &done);
        deed.wrote &= done.is_ok();
        if may || !deed.gone.is_empty() || !deed.also.is_empty() { if let Some(k) = &self.keeper { k.after(deed); } }
        done
    }
    /// A click with its point on the middle of what it names (aimed.rs). Ok with a remark if it was moved, and Err if nothing is to be clicked.
    fn on_it(&mut self, a: &Value) -> Result<(Value, String), String> {
        /// How far a thing may be from its point, in pixels of the picture. The misses were 12 and 23.
        const REACH: f64 = 45.0;
        self.found = None;
        let same = || Ok((a.clone(), String::new()));
        let Some(what) = a["what"].as_str().filter(|w| !w.trim().is_empty()) else { return same() };
        let (Some(s), Ok(p)) = (self.seen.as_ref().map(|s| (s.x, s.y, s.scale)), self.point(a, "x", "y")) else { return same() };
        let (Some(x), Some(y)) = (p["point"]["x"].as_f64(), p["point"]["y"].as_f64()) else { return same() };
        let (x, y) = (x as i32, y as i32);
        if self.work.as_ref().is_some_and(|w| w.game) { return same(); }
        let top = self.work.as_ref().map_or_else(|| root(x, y), |w| under(w.window, (x, y)));
        if top == 0 || minimized(top) || self.work.is_none() && pointer::game(top, &path_of(top)) { return same(); }
        let small = |(x, y): (i32, i32)| (((x as f64 - s.0) / s.2).round(), ((y as f64 - s.1) / s.2).round());
        let moved = |to: (i32, i32), name: &str| { let (to, from) = (small(to), small((x, y))); let mut b = a.clone(); b["x"] = json!(to.0); b["y"] = json!(to.1);
            let by = |n: f64, less: &str, more: &str| if n.abs() < 1.0 { None } else { Some(format!("{:.0} {}", n.abs(), if n > 0.0 { more } else { less })) };
            let way = [by(to.0 - from.0, "to the left", "to the right"), by(to.1 - from.1, "higher", "lower")].into_iter().flatten().collect::<Vec<_>>().join(" and ");
            (b, if way.is_empty() { String::new() } else { format!("\"{}\" was clicked at {:.0}, {:.0}: {way} than your point. ", name.chars().take(50).collect::<String>(), to.0, to.1) }) };
        // A window that was meant by its name is not searched in the picture: OpenCode was taken for Tephra.
        if self.work.is_none() { if let Some(name) = crate::aimed::window_of(what).filter(|_| !taskbar(top)) {
            let wants = name.to_lowercase();
            let fits = |w: usize| if wants == "tephra" { ours(w) } else { fits_app(&title(w), &program(w), &wants).is_some() || title(w).to_lowercase().contains(&wants) };
            if !fits(top) && windows().into_iter().any(fits) { return Err(format!("It was not clicked: at that point is the window \"{}\", not {name}. Call window with \"{name}\" and front true. ", title(top))); }
        } }
        if let Some((n, place)) = crate::cell::named(what).and_then(|n| Some((crate::cell::address(&n)?, n))).filter(|_| quiet::cells(top).is_some() || calc(top)) {
            let found = if calc(top) { ask::calc(top, x, y, n) } else { ask::excel(top, x, y, n) };
            if let Some((here, Some(there))) = found { if !here.name.is_empty() && !crate::cell::fits(&place, &here.name, &here.holds) && !there.has(x, y) { return Ok(moved(((there.at[0] + there.at[2]) / 2, (there.at[1] + there.at[3]) / 2), &place)); } }
            return same();
        }
        let (bar, reach) = (taskbar(top), (REACH * s.2) as i32);
        // A sheet has thousands of cells, and going through them took three seconds. What lies in it was found above, by its cell.
        let office = quiet::cells(top);
        if office.is_some_and(|g| { let r = place(g); x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3] }) { return same(); }
        let there = ask::at(top, x, y);
        if !bar && crate::aimed::sure(what, there.as_deref()) { if there.is_some() { self.found = Some((x, y)); } return same(); }
        if calc(top) && there.as_deref().is_some_and(|t| t.starts_with("table")) { return same(); }
        let part = if office.is_some() { quiet::part_at(top, x, y) } else { top };
        let mut all = ask::around(&[part], y, reach * 2);
        if bar { for t in &mut all { t.name = crate::aimed::on_bar(&t.name); } }
        match crate::aimed::aim(what, &all, (x, y), if bar { (i32::MAX / 2, reach) } else { (reach, reach) }) {
            crate::aimed::Aim::Stay => {
                // A few pixels too low at the end of a window, and the taskbar was hit instead: "Sheet1" of Excel.
                if bar {
                    let Some(w) = windows().into_iter().find(|w| !minimized(*w) && !places::system(&quiet::class(*w)) && title(*w) != NO_TITLE && { let r = place(*w); x >= r[0] && x < r[0] + r[2] && y - reach < r[1] + r[3] && y > r[1] }) else { return same() };
                    let all = ask::around(&[w], y, reach);
                    if let crate::aimed::Aim::To(n) = crate::aimed::aim(what, &all, (x, y), (reach, reach)) { return Ok(moved(crate::aimed::spot(&all, n, (x, y)), &all[n].name)); }
                    return Err(format!("It was not clicked: at that point is the taskbar, not {what}. The window \"{}\" ends above it. ", title(w)));
                }
                // Said once for a point. If the model clicks it again, it means it.
                if self.mixed == Some((x, y)) { return same(); }
                if let Some((hit, n)) = crate::aimed::elsewhere(what, &all, (x, y)) {
                    self.mixed = Some((x, y));
                    let at = small(crate::aimed::spot(&all, n, all[n].middle()));
                    return Err(format!("It was not clicked: at that point is \"{}\", and \"{}\" is at {:.0}, {:.0}. Click there. If you do mean what is at your point, do the same click again. ", all[hit].name.chars().take(50).collect::<String>(), all[n].name.chars().take(50).collect::<String>(), at.0, at.1));
                }
                same()
            }
            crate::aimed::Aim::To(n) => {
                let to = moved(crate::aimed::spot(&all, n, (x, y)), &all[n].name);
                self.found = self.point(&to.0, "x", "y").ok().and_then(|p| Some((p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32)));
                Ok(to)
            }
            crate::aimed::Aim::Which(many) => Err(format!("It was not clicked: {} things there fit that equally well: {}. Click in the middle of the one you mean. ", many.len(), many.iter().map(|n| { let at = small(all[*n].middle()); format!("\"{}\" at {:.0}, {:.0}", all[*n].name.chars().take(50).collect::<String>(), at.0, at.1) }).collect::<Vec<_>>().join("; "))),
        }
    }
    /// What the taskbar holds, by name. A model felt its way along it for half a minute, one icon after the other.
    fn on_bar(&self, bar: usize, find: &str) -> String {
        let Some(s) = &self.seen else { return String::new() };
        let r = place(bar);
        let all: Vec<String> = ask::around(&[bar], r[1] + r[3] / 2, r[3]).into_iter().filter(|t| t.usable && (find.is_empty() || t.name.to_lowercase().contains(find)))
            .map(|t| { let m = t.middle(); ((m.0 as f64 - s.x) / s.scale, (m.1 as f64 - s.y) / s.scale, t.name) }).filter(|(x, y, _)| *x >= 0.0 && *y >= 0.0 && *x < s.width && *y < s.height)
            .map(|(x, y, name)| format!("\"{}\" {x:.0},{y:.0}", name.chars().take(50).collect::<String>())).take(40).collect();
        if all.is_empty() { String::new() } else { format!("On the taskbar: {}. ", all.join("; ")) }
    }
    fn run_it(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        // What was looked for under the mouse on the taskbar is told with all the others there.
        if name == "move" && self.work.is_none() {
            let at = self.point(a, "x", "y").ok().and_then(|p| Some((p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32)));
            let bar = at.map(|(x, y)| root(x, y)).filter(|w| taskbar(*w));
            let mut done = self.acted(name, a)?;
            if let Some(said) = bar.map(|b| self.on_bar(b, "")).filter(|s| !s.is_empty()) { done[1]["text"] = json!(said + done[1]["text"].as_str().unwrap_or_default()); }
            return Ok(done);
        }
        // Office takes a second for its window to save. Meanwhile the model went to the File menu.
        if name == "press" && keys(a).last().is_some_and(|k| k == "f12") && ["XLMAIN", "OpusApp", "PPTFrameClass"].contains(&quiet::class(self.mine()).as_str()) {
            let asked = SystemTime::now();
            let done = self.acted(name, a)?;
            if done[1]["text"].as_str().is_some_and(|t| t.contains("Nothing was")) { return Ok(done); }
            return if self.window_came(asked, true) { self.show("The window to save has opened. ") } else { Ok(done) };
        }
        if name != "click" || self.seen.is_none() || self.strayed(true)? { return self.acted(name, a); }
        let (a, said) = match self.on_it(a) { Ok(found) => found, Err(why) => return self.show(&why) };
        let mut done = self.acted(name, &a)?;
        if !said.is_empty() && !done[1]["text"].as_str().is_some_and(|t| t.contains("It was not clicked") || t.contains("Nothing was")) { done[1]["text"] = json!(said + done[1]["text"].as_str().unwrap_or_default()); }
        Ok(done)
    }
    fn acted(&mut self, name: &str, a: &Value) -> Result<Value, String> {
        if ["wait", "wait_and_press"].contains(&name) {
            let (before, watching) = (self.glance().1, self.watch());
            let done = self.carry_out(name, a, None)?;
            let after = self.glance().1;
            return Ok(clipped(done, watching, &before, &after));
        }
        if ["see", "work_in", "window", "point_out", "controls"].contains(&name) { return self.carry_out(name, a, None); }
        if name == "use_control" {
            let _ = self.strayed(false)?;
            let (window, shows) = self.glance();
            let act = Act { name: format!("use {} {}", a["name"].as_str().unwrap_or_default(), a["value"].as_str().unwrap_or_default()), at: vec![] };
            let words = self.rounds.before(&act, window, &shows).words(false);
            if self.circling(&words) { return self.show(&format!("{CIRCLES}{words}")); }
            // A button by its name may make something flash up as well as a click does.
            let (first, watching) = (shows, self.watch());
            let done = self.use_control(a);
            let (window, shows) = self.after.take().unwrap_or_else(|| self.glance());
            self.rounds.after(window, &shows);
            let mut done = done?;
            if !words.is_empty() { done[1]["text"] = json!(words + done[1]["text"].as_str().unwrap_or_default()); }
            // What was looked at last may still have shown it, and then it would be taken for known.
            let end = self.glance().1;
            return Ok(clipped(done, watching, &first, &end));
        }
        if self.strayed(aim(name, a).is_some_and(|m| matches!(m, Aim::At(_))))? { return self.show(RESIZED); }
        if let Some(window) = self.work.as_ref().filter(|w| w.way != Way::Real).map(|w| w.window) {
            if self.yield_to_user(window, self.last_glance.as_ref())? {
                return self.show("Nothing was done yet: the user was using this window, so look at what it shows now. ");
            }
        }
        if ["click", "press"].contains(&name) { if let Some(why) = self.careful(a) { return self.show(&why); } }
        let mut act = act(name, a);
        if let Some(s) = &self.seen { for p in &mut act.at { *p = (p.0 / s.width, p.1 / s.height); } }
        let (window, shows) = self.glance();
        let seen = self.rounds.before(&act, window, &shows);
        let words = seen.words(name == "click");
        if name != "move" && (self.circling(&words) || self.circles.0.toggles(&act)) { return self.show(&format!("{CIRCLES}{words}")); }
        // What the program itself says is at the point, for a model that wants to know, or whose clicks do nothing.
        let point = if name == "move" || name == "click" && !words.is_empty() && seen.aims() { self.point(a, "x", "y").ok() } else { None };
        let there = |me: &Self| point.and_then(|p| {
            let (x, y) = (p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32);
            ask::at(me.work.as_ref().map_or_else(|| root(x, y), |w| under(w.window, (x, y))), x, y)
        }).map(|t| format!("At that point is: {t}. ")).unwrap_or_default();
        if seen.enough() {
            let now = self.show(&format!("Nothing was done. {}{words}Do something else first. ", there(self)))?;
            return self.closer(now, name == "click" && seen.aims(), a);
        }
        let before = (window, shows);
        #[cfg(feature = "trace")]
        if let Some(w) = self.work.as_ref().map(|w| w.window) {
            crate::trace::begin(&self.folder, name, move || shown(w).map_or_else(|_| vec![0; 960 * 540 * 4], |(p, wide, high)| thin(&p, wide as usize, high as usize, 960, 540)));
        }
        let watching = self.watch();
        self.pre_glance = Some(before.clone());
        self.after = None;
        let done_res = self.carry_out(name, a, Some(&before));
        self.pre_glance = None;
        let mut done = done_res?;
        let already = done[1]["text"].as_str().unwrap_or_default().contains("At that point is:");
        let there = if already { String::new() } else { there(self) };
        let (window, shows) = self.after.take().unwrap_or_else(|| self.glance());
        let toggled = self.rounds.after(window, &shows);
        let toggle = if toggled && words.is_empty() {
            if name == "click" { "Clicking here is toggling this back and forth: the window now looks just as it did 2 clicks ago. " }
            else { "Repeating this is toggling it back and forth: the window now looks just as it did 2 actions ago. " }
        } else { "" };
        if !toggle.is_empty() && self.work.as_ref().is_some_and(|w| !w.game) { self.circles.0.toggled(&act); }
        // The last stroke of a batch counts too, whatever was picked before it.
        let stroke = if name == "drag" { Some(a) } else { a["steps"].as_array().and_then(|l| stroke_of(l)) };
        let words = match stroke.zip(self.seen.as_ref()) {
            Some((d, s)) if self.work.is_some() && window == before.0 && blank(d, (s.width, s.height), &before.1, &shows) => words + UNSEEN,
            _ => words,
        };
        // A picture alone does not tell what lies under a chart that was just moved or sized.
        let words = if stroke.is_some() && self.work.as_ref().is_none_or(|w| !w.game) { words + &self.lies_on(window) } else { words };
        // One close-up may be there already.
        if name == "click" && (!words.is_empty() && seen.aims() || toggled) && done.as_array().is_some_and(|d| d.len() < 3) { done = self.closer(done, true, a)?; }
        if !words.is_empty() || !there.is_empty() || !toggle.is_empty() { done[1]["text"] = json!(there + &words + toggle + done[1]["text"].as_str().unwrap_or_default()); }
        Ok(clipped(done, watching, &before.1, &shows))
    }

    /// What a call names or hits in Tephra's own window. None if it goes elsewhere. Looked up before the click, as the window may be another one after it.
    fn own_names(&self, name: &str, a: &Value) -> Option<Vec<String>> {
        // A task has no tool for the settings.
        if self.work.is_some() || !["click", "drag", "press", "use_control", "controls", "steps"].contains(&name) || crate::alone::on(&self.folder, self.who.as_ref()) { return None; }
        let steps = if name == "steps" { a["steps"].as_array().map_or(&[][..], |l| l) } else { std::slice::from_ref(a) };
        let (mut names, mut here) = (vec![], false);
        for s in steps {
            let does = if name == "steps" { s["do"].as_str().filter(|d| *d != "steps").unwrap_or_default() } else { name };
            let window = if ["use_control", "use", "controls"].contains(&does) { Some(front()) } else { self.aimed(does, s) };
            let Some(window) = window.filter(|w| title(*w) == "Tephra" && ours(*w)) else { continue };
            here = true;
            names.extend(["what", "name"].iter().filter_map(|k| s[*k].as_str()).map(String::from));
            let at = if s["x"].is_null() { None } else { self.point(s, "x", "y").ok() };
            if let Some((x, y)) = at.and_then(|p| p["point"]["x"].as_f64().zip(p["point"]["y"].as_f64())) { names.extend(ask::at(window, x as i32, y as i32).and_then(|t| t.split('"').nth(1).map(String::from))); }
        }
        here.then_some(names)
    }

    /// Tells once what is still not done, if the model goes on with something else after a call that was turned down.
    fn remind(&mut self, name: &str, a: &Value, turned: bool, done: Result<Value, String>) -> Result<Value, String> {
        if !["type", "steps", "use_control", "click", "press"].contains(&name) { return done; }
        let now = types(name, a);
        if turned { if !now.is_empty() { self.missed = Some(now); } return done; }
        let Some(missed) = self.missed.take().filter(|m| !m.iter().all(|t| now.contains(t))) else { return done };
        if now.is_empty() { self.missed = Some(missed); return done; }
        let words = format!("Still NOT done: {}. That call was turned down because the user wrote to you, whatever the window looks like. Do it now if it is still wanted, and do not tick it off before. ", missed.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(", "));
        done.map(|mut d| { if let Some(t) = d.as_array_mut().and_then(|l| l.iter_mut().find(|i| i["type"] == "text")) { t["text"] = json!(words + t["text"].as_str().unwrap_or_default()); } d })
    }
    /// What was typed in this batch and is in no field, if the last of these steps now sends or saves it. A click beside a field lets the text
    /// go nowhere, and an empty form was sent. Where a window does not tell what its fields hold, nothing is held back.
    fn missing(&self, steps: &[Value]) -> Option<String> {
        let texts = to_send(steps);
        let w = self.work.as_ref().filter(|w| !texts.is_empty() && w.way != Way::Real && !w.game)?;
        // In a sheet or a document the text is not in a field.
        if ["XLMAIN", "OpusApp", "PPTFrameClass"].contains(&quiet::class(w.window).as_str()) { return None; }
        absent(&texts, &ask::fields(keyed(w.window)))
    }
    /// Whether typed text is in its field, as far as the program tells or its window shows.
    fn arrived(&self, a: &Value, before: Option<&(usize, Vec<u8>)>) -> String {
        let Some(w) = self.work.as_ref().filter(|w| w.way != Way::Real) else { return String::new() };
        let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let words = one(a["text"].as_str().unwrap_or_default());
        if let Some(holds) = w.last.filter(|_| w.cursor).and_then(|(x, y)| ask::holds(under(w.window, (x, y)), x, y)) {
            let holds = one(&holds);
            let short: String = holds.chars().take(200).collect();
            return if holds.contains(&words) { format!("The field now holds \"{short}\". ") } else { format!("The text did not arrive as typed: the field holds \"{short}\". Click into it and type with replace. ") };
        }
        // A window that looks exactly as before has taken no text. One where other things move does not tell.
        match (before, &self.after) {
            (Some(b), Some(n)) if b.0 == n.0 && b.1 == n.1 => "Nothing in the window changed, so the text did not arrive. Click into the field first, then type. ".into(),
            _ => String::new(),
        }
    }

    fn carry_out(&mut self, name: &str, a: &Value, pre: Option<&(usize, Vec<u8>)>) -> Result<Value, String> {
        if name != "see" && name != "wait" { self.step_back(); }
        if name != "window" { if let Some(window) = self.unasked(name, a)? { return self.take(window, TAKEN); } }
        match name {
            "see" => self.see(a["screen"].as_u64()),
            "window" => self.window(a),
            "point_out" => self.point_out(a),
            "controls" => self.controls(a),
            "work_in" => self.work_in(a["window"].as_str().unwrap_or_default()),
            "wait" => self.wait(a["seconds"].as_f64().unwrap_or(30.0), &[], a["through"] == true),
            "wait_and_press" => {
                let names: Vec<&str> = a["buttons"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                if names.is_empty() { return Err("buttons is missing.".into()); }
                self.wait(a["seconds"].as_f64().unwrap_or(30.0), &names, false)
            }
            "steps" => {
                self.dull.2 = 0;
                let list = a["steps"].as_array().map_or(&[][..], |l| l);
                let mut done = self.steps(list)?;
                if let Some(before) = pre.filter(|_| list.iter().all(|a| a["do"] == "press")) {
                    let keys: Vec<_> = list.iter().filter(|a| sound_of(a).is_none()).map(pressed).collect();
                    done = self.keyed(done, before, &keys)?;
                }
                // Clicks of a batch lie beside each other because they are meant to.
                self.tries = Tries::default();
                Ok(done)
            }
            _ => {
                if self.fetch(name, a) { return self.show(FETCHED); }
                let before = (name == "click").then(|| pre.cloned().unwrap_or_else(|| self.glance()));
                let before_look = (name == "click").then(|| self.seen.as_ref().map(|s| (s.width as usize, s.look.clone()))).flatten();
                let (action, times, mut note) = self.plan(name, a)?;
                let click_px = (name == "click").then(|| action["from"]["point"]["x"].as_f64().zip(action["from"]["point"]["y"].as_f64()).map(|(x, y)| (x as i32, y as i32))).flatten();
                let mut done = self.act(action, times)?;
                // A switch is small, and whether it is on is easily misread: "it is on now" was said twice while it was off.
                if name == "click" && times == 1 && for_a_switch(a["what"].as_str().unwrap_or_default()) {
                    let at = self.point(a, "x", "y").ok().and_then(|p| Some((p["point"]["x"].as_f64()? as i32, p["point"]["y"].as_f64()? as i32)));
                    if let Some((called, on)) = at.and_then(|at| ask::switched(&self.mine_and_popups(), at)) { done[1]["text"] = json!(format!("\"{called}\" is {} now. {}", if on { "ON" } else { "OFF" }, done[1]["text"].as_str().unwrap_or_default())); }
                }
                let after = before.as_ref().map(|_| self.after.take().unwrap_or_else(|| self.glance()));
                let answered = before.as_ref().zip(after.as_ref()).is_none_or(|(b, n)| self.answered(a, b, n));
                let greyed = before_look.as_ref().zip(self.seen.as_ref()).zip(a["x"].as_f64().zip(a["y"].as_f64()))
                    .is_some_and(|(((w, pre), s), at)| *w == s.width as usize && closeup::greyed(pre, &s.look, *w, at));
                if name == "click" && (!answered || greyed) {
                    if let Some(t) = click_px.and_then(|(x, y)| ask::at(self.work.as_ref().map_or_else(|| root(x, y), |w| under(w.window, (x, y))), x, y)) {
                        note += &format!("At that point is: {t}. ");
                    } else if greyed {
                        note += "What you clicked looks greyed out (disabled). ";
                    }
                }
                if let (Some(before), Some(after)) = (&before, &after) { note += self.dulled(a, before, after, answered); note += self.learn(answered); } else { self.dull.2 = 0; }
                self.after = after;
                if name == "type" && !done[1]["text"].as_str().is_some_and(|t| t.contains(PARTLY)) { note += &self.arrived(a, pre); }
                done[1]["text"] = json!(note + done[1]["text"].as_str().unwrap_or_default());
                if let Some(before) = pre.filter(|_| name == "press") { return self.keyed(done, before, &[pressed(a)]); }
                let stuck = before.is_some() && (self.tried(a, answered) || self.dull.2 == 3);
                self.closer(done, stuck, a)
            }
        }
    }

    /// What the controller has to do for one action, how many times, and a remark for the model.
    fn plan(&mut self, name: &str, a: &Value) -> Result<(Value, usize, String), String> {
        let words = |k: &str| a[k].as_str().filter(|s| !s.is_empty()).ok_or(format!("{k} is missing."));
        let focused = json!({ "focused": true });
        let once = |action: Value| Ok((action, 1, String::new()));
        match name {
            // A drag that ends where it starts is a click that is held. The controller's own click is over too soon for games.
            "click" => {
                let target = self.point(a, "x", "y")?;
                // Ctrl was taken and left out without a word, and two files took the model a minute and a half.
                if let Some(key) = keys(a).into_iter().find(|k| ["ctrl", "control", "shift"].contains(&k.as_str())) {
                    let at = (target["point"]["x"].as_f64().unwrap_or(0.0) as i32, target["point"]["y"].as_f64().unwrap_or(0.0) as i32);
                    let window = self.work.as_ref().map_or_else(|| root(at.0, at.1), |w| under(w.window, at));
                    return match ask::join(window, at.0, at.1).filter(|_| key != "shift") {
                        Some(said) => Ok((json!({ "action": "move_pointer", "target": target }), 1, said)),
                        None => Err(format!("It was not clicked: {key} cannot be held with a click {}. ", if key == "shift" { "here. Click each one with ctrl, or click the first and press shift+down" } else { "on this. It works on the items of a list, such as files. A link opens in a new tab with the middle button" })),
                    };
                }
                let hold = a["hold"].as_u64().unwrap_or(PRESS).clamp(PRESS, 10_000);
                let note = match a["remember"].as_str().map(str::trim).filter(|n| !n.is_empty()) { Some(name) => self.remember(name, &target)?, None => String::new() };
                let count = a["count"].as_u64().unwrap_or(1).clamp(1, 3) as usize;
                let mut action = json!({ "action": "drag", "from": target, "to": target, "button": a["button"].as_str().unwrap_or("left"), "duration_ms": hold, "steps": 2 });
                // Several clicks in a row on one spot are single ones, unless a double click is asked for.
                if count > 1 && self.work.as_ref().is_some_and(|w| w.way != Way::Real) { action["double"] = json!(true); }
                Ok((action, count, note))
            }
            "move" => once(json!({ "action": "move_pointer", "target": self.point(a, "x", "y")? })),
            "drag" => {
                let (mut from, to) = (self.point(a, "x", "y")?, self.point(a, "to_x", "to_y")?);
                let mut note = String::new();
                let at = (from["point"]["x"].as_f64().unwrap_or(0.0) as i32, from["point"]["y"].as_f64().unwrap_or(0.0) as i32);
                // With the user's own mouse it is the window at that point.
                let window = match &self.work { Some(w) => (!w.game && w.way != Way::Real).then_some(w.window), None => Some(root(at.0, at.1)).filter(|w| *w != 0 && !pointer::game(*w, &path_of(*w))) };
                if let (Some(window), Some(s)) = (window, &self.seen) {
                    if let Some((x, y)) = handle(&ask::framed(&[window]), at, (NEAR * s.scale) as i32) {
                        (from["point"]["x"], from["point"]["y"]) = (json!(x), json!(y));
                        note = format!("The drag began exactly on the handle of what is selected, at {:.0}, {:.0}. ", (x as f64 - s.x) / s.scale, (y as f64 - s.y) / s.scale);
                    }
                }
                Ok((json!({ "action": "drag", "from": from, "to": to }), 1, note))
            }
            "scroll" => once(json!({ "action": "scroll", "target": self.point(a, "x", "y")?, "direction": words("direction")?, "amount": a["amount"].as_u64().unwrap_or(5).clamp(1, 100) })),
            "type" => {
                let text = words("text")?;
                // The name that comes to mind for it is not the one Windows knows.
                let text = if text.trim().eq_ignore_ascii_case("shell:recyclebin") && quiet::class(self.mine()) == "CabinetWClass" { "shell:RecycleBinFolder" } else { text };
                if text.chars().count() > TYPED { return Err(format!("Type at most {TYPED} characters at a time.")); }
                self.meant(a, &[])?;
                let mut replace = a["replace"] == true;
                // In a document only what is selected is replaced, by typing over it. All of it is never meant: once a whole letter was gone
                // when one number in it was to be changed.
                let game = self.work.as_ref().map_or_else(|| { let w = front(); pointer::game(w, &path_of(w)) }, |w| w.game);
                if replace && !game {
                    let (at, real) = self.work.as_ref().map_or((None, true), |w| (w.last.filter(|_| w.cursor), w.way == Way::Real && front() == w.window));
                    const SELECT: &str = "Select what is to be replaced, for example with a double click, and type without replace. For all of it press ctrl+a first.";
                    let mine = self.mine();
                    let sheet = keyed(mine) == mine && match quiet::class(mine).as_str() { "XLMAIN" => true, _ => calc(mine) };
                    match ask::instead(&self.mine_and_popups(), at, real) {
                        ask::Instead::Selected => replace = false,
                        ask::Instead::Field(p) => if let Some(w) = self.work.as_mut() { (w.last, w.cursor) = (Some(p), true); },
                        // What is typed into a cell takes the place of what was there.
                        _ if sheet => replace = false,
                        ask::Instead::Nothing => return Err(format!("Nothing was typed: this is a document, and nothing is selected in it. {SELECT}")),
                        ask::Instead::Unknown => return Err(format!("Nothing was typed: this program does not tell what replace would take the place of. {SELECT}")),
                    }
                }
                // A field that takes its whole text from outside needs no keys, whoever's they are.
                if replace { if let Some((w, (x, y))) = self.work.as_ref().filter(|w| w.way == Way::Real).and_then(|w| Some((w.window, w.last?))) {
                    if ask::fill(under(w, (x, y)), x, y, text) { return once(json!({ "action": FILLED })); }
                } }
                // With the user's own keyboard the usual keys do it.
                if replace && self.work.as_ref().is_none_or(|w| w.way == Way::Real) {
                    let note = self.carry(json!({ "action": "hotkey", "target": focused, "keys": ["ctrl", "a"] }), 1)?;
                    if !note.is_empty() { return Err(note); }
                }
                let mut action = json!({ "action": "type_text", "target": focused, "text": text, "interval_ms": KEY_GAP });
                // The controller takes no words it does not know.
                if replace && self.work.as_ref().is_some_and(|w| w.way != Way::Real) { action["replace"] = json!(true); }
                once(action)
            }
            "press" => {
                words("keys")?;
                let mut keys = keys(a);
                self.meant(a, &keys)?;
                // The new page for saving takes no whole path. Excel answered one with a message, and it took a model 50 seconds and 16 steps.
                let mut note = String::new();
                if keys == ["ctrl", "s"] {
                    let window = self.work.as_ref().map_or_else(front, |w| w.window);
                    if ["XLMAIN", "OpusApp", "PPTFrameClass"].contains(&quiet::class(window).as_str()) && held::nameless(window) {
                        keys = vec!["f12".into()];
                        note = "It was never saved, so F12 was pressed for the window for saving, which takes a whole path as the name: type it with replace, then press enter. ".into();
                    }
                }
                if self.work.as_ref().is_some_and(|w| w.way != Way::Real) { if let Some(k) = keys.iter().find(|k| !quiet::known(k)) { return Err(format!("There is no key named {k}. For a sign use type.")); } }
                let hold = a["hold"].as_u64().unwrap_or(HOLD).clamp(HOLD, 10_000);
                let action = if keys.len() == 1 { json!({ "action": "hold_key", "target": focused, "key": keys[0], "duration_ms": hold }) } else { json!({ "action": "hotkey", "target": focused, "keys": keys }) };
                Ok((action, 1, note))
            }
            _ => Err(format!("There is no tool named {name}.")),
        }
    }
}

/// Says that the tool for the settings does in one call what the model is at in Tephra's own window. Asked for a louder voice, it typed
/// into the box in the panel, pressed Enter and looked three times.
fn by_tool(name: &str, mut names: Vec<String>, done: Result<Value, String>) -> Result<Value, String> {
    done.map(|mut d| {
        let Some(t) = d.as_array_mut().and_then(|l| l.iter_mut().find(|i| i["type"] == "text")) else { return d };
        let said = t["text"].as_str().unwrap_or_default().to_string();
        // The list tells all names, and a control that was used its whole one. How much the model thinks can always be picked below the
        // chat, so in a list it says nothing about what is wanted.
        if name == "controls" { names = said.split('"').filter(|n| crate::own::setting(n) != Some("thinking")).map(String::from).collect(); }
        if name == "use_control" { names.extend(said.split('"').nth(1).map(String::from)); }
        t["text"] = json!(crate::own::by_tool(names.iter().map(String::as_str)) + &said);
        d
    })
}

/// Between two presses on the real keyboard. With 60 ms a game that looks at it once in a while took half of them (2026-12-29).
const APART: Duration = Duration::from_millis(130);
/// The keys that move or turn something in a game.
const MOVES: [&str; 8] = ["left", "right", "up", "down", "a", "d", "w", "s"];
/// Which key a press means, and for how long.
fn pressed(a: &Value) -> (String, u64) { (keys(a).join("+"), a["hold"].as_u64().unwrap_or(HOLD).clamp(HOLD, 10_000)) }

/// So near to a handle, in points of the picture, a drag is meant for it. Measured with a chart in Excel: 5 beside it is a miss.
const NEAR: f64 = 9.0;
/// The corner, or the middle of a side, of something selected that a drag from there is meant for.
fn handle(frames: &[[i32; 4]], (x, y): (i32, i32), near: i32) -> Option<(i32, i32)> {
    // What is hardly larger than its handles is moved, not sized.
    frames.iter().filter(|f| f[2] - f[0] > near * 6 && f[3] - f[1] > near * 6).flat_map(|&[l, t, r, b]| {
        let (across, down) = ((l + r) / 2, (t + b) / 2);
        [(l, t), (across, t), (r, t), (l, down), (r, down), (l, b), (across, b), (r, b)]
    }).filter(|p| (p.0 - x).abs() <= near && (p.1 - y).abs() <= near).min_by_key(|p| (p.0 - x).pow(2) + (p.1 - y).pow(2))
}
/// Names the cells something selected lies on, a few of them.
fn under_it(cells: &[(String, String)], [right, down]: [i32; 2]) -> String {
    if cells.is_empty() { return String::new(); }
    let some: Vec<String> = cells.iter().take(4).map(|(n, v)| format!("{n} ({})", v.chars().take(24).collect::<String>())).collect();
    let more = if cells.len() > some.len() { format!(" and {} more", cells.len() - some.len()) } else { String::new() };
    let way = if right <= down { format!("{right} pixels to the right") } else { format!("{down} pixels down") };
    format!("NOT CLEAR: what is selected hides cells that hold something: {}{more}. Unless the user wants them hidden, this is not done yet. Moved {way}, it leaves all of them free: drag it by an empty place inside it, not by a handle. ", some.join(", "))
}
const UNSEEN: &str = "Where you dragged, nothing looks different. It may have worked all the same, only in a color that does not show there, such as white on white: look which colors and options are set, and which color fills and which one draws lines. Something can be sized only while it is selected and shows its handles: click it first, then drag a corner. ";
/// Whether a drag left nothing to be seen between its two points, in pictures of 960 x 540.
fn blank(d: &Value, (wide, high): (f64, f64), before: &[u8], after: &[u8]) -> bool {
    let at = |x: &str, y: &str| Some(((d[x].as_f64()? * 960.0 / wide) as usize, (d[y].as_f64()? * 540.0 / high) as usize));
    let Some(((a, b), (c, e))) = at("x", "y").zip(at("to_x", "to_y")) else { return false };
    let (left, right, top, low) = (a.min(c), a.max(c).min(959), b.min(e), b.max(e).min(539));
    if right < left + 12 || low < top + 12 || before.len() != 960 * 540 * 4 || after.len() != before.len() { return false; }
    // The mouse itself may be drawn at the end, so a few points do not count.
    let other = (top..=low).flat_map(|y| (left..=right).map(move |x| (y * 960 + x) * 4)).filter(|i| (0..3).any(|k| before[i + k].abs_diff(after[i + k]) > 24)).count();
    other < 40
}
/// Notices when something that changed again and again, such as a progress bar or a counter, has stopped.
#[derive(Default)]
struct Ticking { last: Option<u64>, ticks: Vec<Instant> }
impl Ticking {
    /// `looks` stands for what is shown now. True once it has been still for much longer than it ever was between two changes.
    fn look(&mut self, looks: u64, now: Instant) -> bool {
        if self.last.replace(looks).is_some_and(|l| l != looks) { self.ticks.push(now); }
        let n = self.ticks.len();
        if n < 5 { return false; }
        let longest = self.ticks[n - 5..].windows(2).map(|w| w[1] - w[0]).max().unwrap_or_default();
        now.duration_since(self.ticks[n - 1]) > (longest * 3).max(Duration::from_millis(2500))
    }
}
/// Adds what was there only for a moment to an answer, if anything was.
fn clipped(mut done: Value, watching: Option<clip::Watching>, before: &[u8], after: &[u8]) -> Value {
    let Some((film, frames, last)) = watching.and_then(|w| w.end(before, after)) else { return done };
    if let Some(list) = done.as_array_mut() {
        list.push(json!({ "type": "text", "text": format!("{} of {frames} frame{} within {last:.1} seconds. The picture above shows how it ended.", clip::CLIP, if frames == 1 { "" } else { "s" }) }));
        list.push(json!({ "type": "video", "mimeType": "video/avi", "data": BASE64_STANDARD.encode(film) }));
    }
    done
}
/// Whether a step is the one before it once more: the same key, or a click on the same spot.
fn repeats(before: &Value, a: &Value) -> bool {
    let near = |k: &str| before[k].as_f64().zip(a[k].as_f64()).is_some_and(|(p, q)| (p - q).abs() <= 3.0);
    before["do"] == a["do"] && match a["do"].as_str() { Some("press") => before["keys"] == a["keys"], Some("click") => near("x") && near("y") && before["button"] == a["button"], _ => false }
}
/// Whether a step's point should be compared against the last picture before carrying it out.
fn check_step(index: usize, step: &Value, near: bool) -> bool {
    index > 0 && step["later"] != true && !near && step["do"] != "move"
}
/// Whether `steps` should wait for the window to settle after a chunk ending before `next`.
fn settle_after_chunk(list: &[Value], next: usize) -> bool {
    next >= list.len() || list[next]["later"] == true || matches!(list[next]["do"].as_str(), Some("type" | "press"))
}

fn tools() -> Value {
    let number = |what: &str| json!({ "type": "number", "description": what });
    let (x, y) = (number("Pixels from the left of the last picture"), number("Pixels from the top of the last picture"));
    const LONG: &str = "A script that waits must begin with this line, or it is cut off after 10 seconds: // @exec: {\"yield_time_ms\": 130000}";
    let seconds = json!({ "type": "number", "description": "The longest to wait, up to 120" });
    let window = json!({ "type": "string", "description": "Part of the title of the window you mean. If it is behind another, it comes to the front and nothing is typed yet" });
    let replace = json!({ "type": "boolean", "description": "True to put the text in place of all that is in the field, instead of selecting or deleting that first. In a document only what is selected is replaced" });
    let tool = |name: &str, what: &str, args: Value, need: &[&str]| json!({
        "name": name,
        "description": format!("{what} Returns a picture of the screen afterwards, or why nothing was done: for (const c of result.content) c.type === 'image' ? image(c) : text(c.text). Of several in one script, only the last picture reaches you"),
        "inputSchema": { "type": "object", "properties": args, "required": need, "additionalProperties": false },
        "annotations": { "readOnlyHint": matches!(name, "see" | "wait" | "work_in" | "point_out" | "controls"), "openWorldHint": false }
    });
    json!([
        tool("see", "Looks at the user's real screen.", json!({ "screen": { "type": "integer", "description": "1 is the main screen. Left out: what you looked at last, a screen or your window." } }), &[]),
        tool("work_in", "Gives you one open window to work in by yourself, with a mouse of your own, also when it is behind others. The user goes on using their mouse and keyboard meanwhile. Call this first for any job in one app or game. Pictures and points are then of that window alone. You are not bound to it: when the user means the PC, another program or what lies around the window, leave with see and a screen number, or go on in another window with work_in or window. If the user has switched your own mouse off, it brings the window to the front instead, and you use the screen and their mouse.", json!({ "window": { "type": "string", "description": "Part of the window's title" } }), &["window"]),
        tool("window", "Opens a program by its name if it is not open, and moves, sizes or maximizes its window on any screen or brings it to the front, without the user's mouse. This is the way whenever the user speaks of the window itself, for example that it is hidden behind another or should fill the screen. \"Tephra\" is this app itself, not Claude or another window with that word in its title. You then work in that window, as after work_in. When the user says which monitor to use, call this with monitor alone before anything else: what you open then goes there.", json!({ "monitor": { "type": "string", "description": "Where you open things from now on, in the user's words: second, left, right, main, upright. any: no certain one" }, "always": { "type": "boolean", "description": "True if they want that monitor in every chat" }, "window": { "type": "string", "description": "The program's name, or part of the window's title" }, "screen": { "type": "integer", "description": "The screen it goes to" }, "x": { "type": "number", "description": "Its left edge, in pixels of a picture of that screen. Left out: in the middle" }, "y": { "type": "number", "description": "Its top edge, likewise" }, "width": { "type": "number" }, "height": { "type": "number" }, "front": { "type": "boolean", "description": "True to bring it in front of all others, when the user wants to see it" }, "maximize": { "type": "boolean", "description": "True to let it fill the screen" }, "minimize": { "type": "boolean", "description": "True to put it away into the taskbar" } }), &[]),
        tool("click", "Clicks a point on the user's real screen.", json!({ "what": { "type": "string", "description": "What is at that point, in a few words. The user is asked with it" }, "x": x, "y": y, "button": { "type": "string", "enum": ["left", "right", "middle"] }, "count": { "type": "integer", "description": "2 for a double click" }, "hold": { "type": "integer", "description": "Milliseconds to keep the button down, up to 10000, for buttons that count on while they are held" }, "remember": { "type": "string", "description": "A name for this button, such as OK, if it will come back. wait_and_press then presses it by itself" } }), &["what", "x", "y"]),
        tool("wait", &format!("Waits until something visibly changes in the window in front, such as a message that opens. Ends after 3 seconds without anything new, and movement that goes on all the time is not new. {LONG}"), json!({ "seconds": seconds, "through": { "type": "boolean", "description": "True to wait longer although nothing new shows: 5 seconds, or with more than 30 seconds the whole time, for example for an install or a download" } }), &["seconds"]),
        tool("wait_and_press", &format!("Like wait, but presses remembered buttons by itself whenever they show up, and goes on waiting. A button is remembered by clicking it once with remember. {LONG}"), json!({ "seconds": seconds, "buttons": { "type": "array", "items": { "type": "string" }, "description": "Names given with remember" } }), &["seconds", "buttons"]),
        tool("steps", &format!("Does up to {STEPS} actions one after another and shows the screen once, at the end. Faster than one at a time: put in one call all that you know already, such as the fields of a dialog and then its button, a text after the click or the style it belongs to, a change and then ctrl+s as the last step, or picking a color by name and then drawing with it. Every point is one in your last picture. It stops by itself and tells you where if something is not as you saw it or a window opens. {LONG}"), json!({ "steps": { "type": "array", "minItems": 1, "maxItems": STEPS, "items": { "type": "object", "required": ["do"], "additionalProperties": false, "properties": {
            "do": { "type": "string", "enum": ["use", "click", "type", "press", "scroll", "drag", "move"], "description": "use is use_control: with name, and text if something is put in" }, "name": { "type": "string", "description": "For use: the name of the button, color or field" }, "kind": { "type": "string" }, "what": { "type": "string", "description": "For click: what is at that point, in a few words. For press: what the key does, if it sends, submits or deletes something" }, "x": x, "y": y, "to_x": x, "to_y": y,
            "button": { "type": "string", "enum": ["left", "right", "middle"] }, "count": { "type": "integer" }, "hold": { "type": "integer", "description": "Milliseconds to keep the button or the key down" }, "text": { "type": "string" }, "replace": replace, "keys": { "type": "string" }, "window": window,
            "direction": { "type": "string", "enum": ["up", "down", "left", "right"] }, "amount": { "type": "integer" },
            "later": { "type": "boolean", "description": "True if this only shows up or changes after an earlier step, so it looks different from your last picture, or if it is meant for a window that an earlier step opens" } } } } }), &["steps"]),
        tool("move", "Moves the mouse to a point without clicking, to find out what is there. Many programs then tell its name, its description, its value and whether it is switched off. Others show it in the picture.", json!({ "x": x, "y": y }), &["x", "y"]),
        tool("controls", "Lists what can be used in the window: buttons, colors, menus, fields, boxes, each with its name, its point in the last picture and how it stands. One look at it is quicker than moving over things to read their names. Browsers and most programs answer, games do not.", json!({ "find": { "type": "string", "description": "Only those with this in their name or kind" } }), &[]),
        tool("use_control", "Presses a button, picks a color, opens a menu, ticks a box or fills a field by its name. Surer than a click, and it needs no mouse, so it works where clicks do nothing. For what you see in the picture you can use the name without calling controls first. To save or open a file, put its whole path into File name, instead of going through folders.", json!({ "name": { "type": "string", "description": "Its name, such as: Save" }, "kind": { "type": "string", "description": "Such as button or edit, if several have that name" },
            "value": { "type": "string", "description": "The text or number to put in. Left out, it is pressed" }, "x": x, "y": y }), &["name"]),
        tool("point_out", "Draws rings with a few words on the user's screen, to show them where something is or what you mean, for example when they ask how something is done. It clicks nothing, and clicks go through it.", json!({ "marks": { "type": "array", "maxItems": draw::MOST, "description": "What to mark. An empty list takes away what is drawn", "items": { "type": "object", "required": ["x", "y"], "additionalProperties": false, "properties": {
            "x": number("The middle, in pixels from the left of the last picture"), "y": number("The middle, in pixels from the top of the last picture"), "width": number("How wide the thing is. Left out: a small circle"), "height": number("How high it is"), "text": { "type": "string", "description": "A few words under it" } } } }, "seconds": { "type": "number", "description": "How long it stays, 8 if left out" } }), &["marks"]),
        tool("drag", "Drags from one point to another.", json!({ "x": x, "y": y, "to_x": x, "to_y": y }), &["x", "y", "to_x", "to_y"]),
        tool("scroll", "Scrolls at a point.", json!({ "x": x, "y": y, "direction": { "type": "string", "enum": ["up", "down", "left", "right"] }, "amount": { "type": "integer", "description": "Wheel steps, 5 if left out" } }), &["x", "y", "direction"]),
        tool("type", "Types text into the window in front, where the cursor is. Click into the field first.", json!({ "text": { "type": "string" }, "replace": replace, "window": window }), &["text", "window"]),
        tool("press", "Presses a key, or keys together.", json!({ "keys": { "type": "string", "description": "For example enter, ctrl+s, win+up (maximize) or alt+f4 (close)" }, "what": { "type": "string", "description": "What it does, if it sends, submits or deletes something, such as: sends the message" }, "hold": { "type": "integer", "description": "Milliseconds to keep one key down, up to 10000, for what moves or turns as long as it is down. Left out: a short tap" }, "window": window }), &["keys", "window"]),
    ])
}

/// Answers MCP requests, one JSON object per line, until Codex closes the pipe.
pub fn serve(folder: PathBuf) {
    // Codex starts this in the project folder, and Windows lets nobody rename a folder that a program sits in.
    if std::env::set_current_dir(&folder).is_err() { let _ = std::env::set_current_dir(std::env::temp_dir()); }
    let running = Running::default();
    // Points are real pixels, whatever size Windows shows things at.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    let (place, over) = (pointer::Shared::default(), Arc::new(AtomicBool::new(false)));
    let drawing = { let (folder, place, over) = (folder.clone(), place.clone(), over.clone()); std::thread::spawn(move || pointer::serve(folder, place, over)) };
    let marks = draw::Shared::default();
    let marking = { let (folder, marks, over) = (folder.clone(), marks.clone(), over.clone()); std::thread::spawn(move || draw::serve(folder, marks, over)) };
    let used_at = edge::Shared::default();
    let edging = { let (folder, used, over) = (folder.clone(), used_at.clone(), over.clone()); std::thread::spawn(move || edge::serve(folder, used, over)) };
    let watched = veil::Watched::default();
    let watching = {
        let (folder, watched, over) = (folder.clone(), watched.clone(), over.clone());
        std::thread::spawn(move || { let of = folder.clone(); veil::serve(folder, watched, over, move || pointer::choice(&of).unseen) })
    };
    let (buttons, ways) = (load_buttons(&folder), load_ways(&folder));
    let mut computer = Computer { folder, louder: None, sheets_told: false, found: None, controller: None, work: None, ways, pointer: place.clone(), watched: watched.clone(), starting: None, seen: None, used: None, state: None, pending: None, running: running.clone(), stopped: Arc::default(), dull: (0.0, 0.0, 0), stirs: Default::default(), marks: marks.clone(), used_at: used_at.clone(), circles: (Circles::default(), SystemTime::now()), missed: None, mixed: None, deleting: None, sent: None, hard: Default::default(), bare: Default::default(), pressed: false, carried: None, tries: Tries::default(), rounds: Rounds::default(), resting: None, lingering: None, told: SystemTime::now(), own_input: None, restore_cursor: None, used_front: false, last_glance: None, pre_glance: None, after: None, who: None, keeper: None, settle: Settle::new(960), restless: 0, moving: false, buttons };
    let stop = computer.stopped.clone();
    let answer_file = computer.folder.join(format!("{ANSWER}{}.json", std::process::id()));
    // Requests are read here while one is carried out, so that Stop reaches it at once.
    let now: Arc<Mutex<Option<Value>>> = Arc::default();
    let (send, asked) = mpsc::channel::<Value>();
    let busy = now.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(ask) = serde_json::from_str::<Value>(&line) else { continue };
            if ask["method"] == "notifications/cancelled" {
                let current = busy.lock().unwrap();
                if current.is_some() && *current == Some(ask["params"]["requestId"].clone()) { stop.store(true, Ordering::Relaxed); halt(&running); }
            } else if send.send(ask).is_err() { break; }
        }
        stop.store(true, Ordering::Relaxed);
        if busy.lock().unwrap().is_some() { halt(&running); }
    });
    let mut out = std::io::stdout();
    for ask in asked {
        let (Some(id), Some(method)) = (ask.get("id"), ask["method"].as_str()) else { continue };
        let p = &ask["params"];
        let answer = match method {
            "initialize" => Ok(json!({ "protocolVersion": p["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": "computer", "version": env!("CARGO_PKG_VERSION") } })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                computer.stopped.store(false, Ordering::Relaxed);
                *now.lock().unwrap() = Some(id.clone());
                computer.who = keep::Who::of(p);
                let done = if switch(&computer.folder).exists() { computer.run(p["name"].as_str().unwrap_or_default(), &p["arguments"]) } else { Err(OFF.into()) };
                *now.lock().unwrap() = None;
                Ok(match done {
                    Ok(content) => {
                        let _ = fs::write(&answer_file, content.to_string());
                        // Codex knows no clips. The relay takes them from that file.
                        let known: Vec<&Value> = content.as_array().into_iter().flatten().filter(|c| c["type"] != "video" && !c["text"].as_str().is_some_and(|t| t.starts_with(clip::CLIP))).collect();
                        json!({ "content": known })
                    }
                    Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                })
            }
            _ => Err(json!({ "code": -32601, "message": "not supported" })),
        };
        let mut reply = json!({ "jsonrpc": "2.0", "id": id });
        match answer { Ok(r) => reply["result"] = r, Err(e) => reply["error"] = e }
        if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() { break; }
    }
    over.store(true, Ordering::Relaxed);
    let _ = drawing.join();
    let _ = marking.join();
    let _ = edging.join();
    let _ = watching.join();
    let _ = fs::remove_file(&answer_file);
    *computer.running.lock().unwrap() = None;
    if let Some(Ok(mut c)) = computer.starting.and_then(|s| s.join().ok()) { c.stop(); }
    if let Some(mut c) = computer.controller { c.stop(); }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_window_for_words_is_waited_for_in_office() {
        let k = |s: &str| s.split('+').map(String::from).collect::<Vec<_>>();
        assert!(finds(&k("ctrl+h"), "OpusApp") && finds(&k("ctrl+f"), "XLMAIN"));
        assert!(!finds(&k("ctrl+h"), "Chrome_WidgetWin_1") && !finds(&k("ctrl+f"), "OpusApp") && !finds(&k("h"), "OpusApp") && !finds(&k("ctrl+shift+h"), "OpusApp"));
    }
    #[test]
    fn an_empty_office_window_is_told() {
        assert!(emptied("Excel").contains("alt+f4") && emptied("Word").contains("grey"));
        assert!(emptied("Budget.xlsx - Excel").is_empty() && emptied("Tephra").is_empty());
        assert!(for_a_switch("Start by voice toggle") && for_a_switch("the Checkbox") && !for_a_switch("Save button"));
    }
    #[test]
    fn a_click_beside_what_it_names_is_known() {
        let c = |name: &str, x: i32, y: i32| ask::Control { kind: "button".into(), name: name.into(), at: (x, y), size: (90, 24), value: None, off: false, on: false };
        let list = [c("Close", 36, 310), c("Browse", 173, 299), c("Save", 400, 20), c("Save As", 36, 234), c("Add a Place", 180, 270)];
        assert!(!related("Browse", "Close") && intended("Browse", &list, (99, 298)) == Some(1));
        assert!(related("Save button", "Save As") && related("location dropdown", "Choose a Location") && related("the blue one", "the") && related("saves the file", "Save"));
        assert_eq!(intended("the Browse button", &list, (173, 299)), None, "it is there");
        assert_eq!(intended("Save As entry", &list, (36, 310)), Some(3), "the longer name is meant");
        assert_eq!(intended("something blue", &list, (36, 310)), None);
        assert_eq!(intended("Save", &[c("Save", 1, 1), c("Save", 300, 300)], (600, 600)), None, "one of two is no answer");
    }
    /// On this PC: what a name opens. Nothing is opened.
    #[test]
    #[ignore]
    fn what_a_name_opens() { for w in std::env::var("NAMES").unwrap().split(',') { let (l, a) = in_start_menu(w); println!("OPENS {w}: {:?} {:?}", l.and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned())), a.map(|a| a.0)); } }
    #[test]
    fn a_message_over_a_button_is_seen() {
        let of = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(covers(&of(&["", "Session check"]), "Place order") && covers(&of(&["I am here"]), "Place order"));
        assert!(!covers(&of(&["Place order"]), "Place order") && !covers(&of(&["", "Place  Order now"]), "Place order") && !covers(&of(&[""]), ""));
    }
    #[test]
    fn what_a_call_types_is_known() {
        let steps = json!({"steps": [{"do": "click", "x": 1, "y": 1}, {"do": "type", "text": "Harbor Travel"}, {"do": "use", "name": "Amount", "value": "120"}, {"do": "press", "keys": "enter"}]});
        assert_eq!(types("steps", &steps), ["Harbor Travel", "120"]);
        assert_eq!((types("type", &json!({"text": "a"})), types("click", &json!({"x": 1})).len()), (vec!["a".to_string()], 0));
    }
    #[test]
    fn what_missed_its_field_is_not_sent() {
        let form = |last: Value| vec![json!({"do": "click", "x": 1, "y": 1, "what": "Supplier field"}), json!({"do": "type", "text": "Beacon Lights"}), json!({"do": "type", "text": "1200"}), last];
        let texts = to_send(&form(json!({"do": "use", "name": "Send"})));
        assert_eq!(texts, ["Beacon Lights", "1200"]);
        assert_eq!(to_send(&form(json!({"do": "click", "x": 1, "y": 9, "what": "Send button"}))).len(), 2);
        assert!(to_send(&form(json!({"do": "click", "x": 1, "y": 9, "what": "Amount field"}))).is_empty());
        assert!(to_send(&form(json!({"do": "use", "name": "Amount", "value": "3"}))).is_empty(), "that fills in a field");
        let has = |f: &[&str]| f.iter().map(|s| Some(s.to_string())).collect::<Vec<_>>();
        assert_eq!(absent(&texts, &has(&["", ""])).as_deref(), Some("Beacon Lights"));
        assert_eq!(absent(&texts, &has(&["Beacon Lights", ""])).as_deref(), Some("1200"));
        assert_eq!(absent(&texts, &has(&["Beacon Lights", "1,200.00"])), None);
        assert_eq!((absent(&texts, &[]), absent(&texts, &[None, Some(String::new())])), (None, None), "a window that does not tell holds nothing back");
    }
    #[test]
    fn a_batch_that_stopped_tells_only_what_it_did() {
        let a = json!({ "steps": [{ "do": "click", "what": "Send button" }, { "do": "type", "text": "hi" }, { "do": "click", "what": "Delete button" }] });
        let list = a["steps"].as_array().unwrap();
        let said = |n: usize, unsure: usize, why: &str| Ok(json!([{}, { "text": format!("Did {n} of 3 steps, then stopped at step {}: {why}{}", n + 1, not_done(&list[n + unsure..])) }]));
        assert_eq!(went("steps", &a, &said(2, 0, "the user wrote to you. ")), vec!["Send button".to_string()], "what was sent stays listed when a later step fails");
        assert_eq!(went("steps", &a, &said(0, 0, "It was not clicked: the user stopped it with Esc. ")), Vec::<String>::new());
        assert_eq!(went("steps", &a, &said(2, 1, "the program has gone. ")), vec!["Send button".to_string(), "Delete button (perhaps)".into()]);
        assert_eq!(went("steps", &a, &Ok(json!([{}, { "text": "All 3 steps done. " }]))).len(), 2);
        assert_eq!(went("steps", &a, &Ok(json!([{}, { "text": RESIZED }]))), Vec::<String>::new());
        assert_eq!(went("steps", &a, &Err("Stopped.".into())), vec!["Send button (perhaps)".to_string(), "Delete button (perhaps)".into()]);
        assert_eq!(went("click", &list[0], &Ok(json!([{}, { "text": "Window in front" }]))), vec!["Send button".to_string()]);
        assert_eq!(went("click", &list[0], &Err("There is nothing called \"Send\" here.".into())), Vec::<String>::new());
    }
    #[test]
    fn names_that_are_typed_for_saving_are_known() {
        let file = std::env::temp_dir().join(format!("tephra-typed-{}.txt", std::process::id()));
        fs::write(&file, "x").unwrap();
        let path = file.to_string_lossy().into_owned();
        let save = |text: &str| json!({ "steps": [{ "do": "press", "keys": "ctrl+shift+s" }, { "do": "type", "text": text }, { "do": "press", "keys": "enter" }] });
        assert_eq!(typed("steps", &save(&path), || false), (vec![file.clone()], vec![]));
        assert_eq!(typed("steps", &save("report.docx"), || false), (vec![], vec!["report.docx".to_string()]));
        assert_eq!(typed("use_control", &json!({ "name": "File name:", "value": "report" }), || false).1, ["report"]);
        assert_eq!(typed("type", &json!({ "text": "Dear Ann" }), || false).1, Vec::<String>::new());
        assert_eq!(typed("type", &json!({ "text": "report.docx" }), || true).1, ["report.docx"]);
        assert_eq!(typed("type", &json!({ "text": "report" }), || true).1, Vec::<String>::new(), "perhaps it is only looked for");
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn what_cannot_be_taken_back_is_noted() {
        assert_eq!(did("click", &json!({ "what": "Send button" })), (false, vec!["Send button".into()]));
        assert_eq!(did("click", &json!({ "what": "Bold button" })), (false, vec![]));
        assert_eq!(did("type", &json!({ "text": "send" })), (true, vec![]));
        assert_eq!(did("use_control", &json!({ "name": "Delete" })), (false, vec!["Delete".into()]));
        assert_eq!(did("steps", &json!({ "steps": [{ "do": "type", "text": "hi" }, { "do": "press", "keys": "enter", "what": "sends the message" }, { "do": "use", "name": "Delete" }] })), (true, vec!["sends the message".into(), "Delete".into()]));
    }
    #[test]
    fn a_shortcut_for_the_whole_program_is_known() {
        assert!(whole(&json!(["ctrl", "s"])) && whole(&json!(["ctrl", "shift", "l"])));
        for k in [json!(["ctrl", "v"]), json!(["ctrl", "a"]), json!(["ctrl", "home"]), json!(["alt", "f1"]), json!(["shift", "s"]), json!([])] { assert!(!whole(&k), "{k}"); }
    }
    /// As Office does it: the dialog is owned by a window that is never seen, and not by the one it lies over.
    #[test]
    fn a_dialog_with_an_unseen_owner_belongs_to_the_window_behind_it() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let _turn = crate::windows_of_a_test();
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let none = std::ptr::null_mut();
            let make = |style: u32, x: i32, size: i32, owner: HWND| { let w = CreateWindowExW(WS_EX_NOACTIVATE, wide("STATIC").as_ptr(), wide("dialogs").as_ptr(), WS_POPUP | style, x, 100, size, size, owner, none, none, std::ptr::null()); w };
            let (sheet, unseen) = (make(0, -3000, 400, none), make(0, -3000, 400, none));
            ShowWindow(sheet, SW_SHOWNOACTIVATE);
            let dialog = make(WS_CAPTION, -2900, 150, unseen);
            ShowWindow(dialog, SW_SHOWNOACTIVATE);
            tell.send((sheet as usize, unseen as usize, dialog as usize)).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, none, 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        });
        let (sheet, unseen, dialog) = told.recv().unwrap();
        assert!(!belongs(dialog, sheet) && belongs(dialog, unseen));
        assert_eq!(popups(sheet), [dialog]);
        assert!(popups(dialog).is_empty(), "the window behind is no dialog of it");
    }
    #[test]
    fn a_drag_beside_a_handle_is_meant_for_it() {
        let chart = [1303, 721, 2024, 1155];
        assert_eq!(handle(&[chart], (2036, 716), 21), Some((2024, 721)), "the miss of 2026-12-30");
        assert_eq!(handle(&[chart], (1660, 1150), 21), Some((1663, 1155)), "the middle of a side");
        assert_eq!(handle(&[chart], (1700, 900), 21), None, "inside it, which moves it");
        assert_eq!(handle(&[chart], (2060, 700), 21), None, "too far away");
        assert_eq!(handle(&[[100, 100, 180, 128]], (178, 126), 21), None, "too small to tell");
        assert_eq!(handle(&[], (0, 0), 21), None);
        assert_eq!(super::under_it(&[], [0, 0]), "");
        let cells: Vec<(String, String)> = (8..14).map(|n| (format!("B{n}"), n.to_string())).collect();
        assert!(super::under_it(&cells, [44, 190]).contains("B8 (8), B9 (9), B10 (10), B11 (11) and 2 more. Unless") && super::under_it(&cells, [44, 190]).contains("44 pixels to the right"));
    }
    #[test]
    fn a_stroke_that_cannot_be_seen_is_told() {
        let (paper, d) = (vec![255u8; 960 * 540 * 4], json!({ "x": 200, "y": 200, "to_x": 600, "to_y": 500 }));
        let with = |x0: usize, y0: usize, n: usize| { let mut p = paper.clone(); for y in y0..y0 + n { for x in x0..x0 + n { p[(y * 960 + x) * 4] = 0; } } p };
        let same = |after: &[u8]| super::blank(&d, (1600.0, 900.0), &paper, after);
        assert!(same(&paper) && same(&with(200, 200, 5)), "nothing, or only the mouse");
        assert!(same(&with(700, 400, 60)), "something elsewhere is not the stroke");
        assert!(!same(&with(200, 200, 30)));
        assert!(!super::blank(&json!({ "x": 200, "y": 200, "to_x": 205, "to_y": 201 }), (1600.0, 900.0), &paper, &paper), "too short to tell");
    }
    #[test]
    fn a_progress_that_stops_ends_the_wait() {
        let t0 = Instant::now();
        let run = |changes: &[u64], until: u64| { let mut t = super::Ticking::default(); (0..until / 100).find(|n| { let ms = n * 100; t.look(changes.iter().filter(|c| **c <= ms).count() as u64, t0 + Duration::from_millis(ms)) }).map(|n| n * 100) };
        let every = |ms: u64, n: u64| (1..=n).map(|k| k * ms).collect::<Vec<_>>();
        assert_eq!(run(&every(1000, 20), 60_000), Some(23_100), "three times its own pace after the last change");
        assert_eq!(run(&every(1000, 200), 60_000), None, "while it goes on, so does the wait");
        assert_eq!(run(&every(1000, 3), 60_000), None, "a few changes are no progress");
        assert_eq!(run(&[&every(1000, 6)[..], &[14_000, 15_000]].concat(), 8_000), None);
    }
    #[test]
    fn the_same_once_more_is_not_waited_for() {
        let click = |x: f64, later: bool| json!({ "do": "click", "x": x, "y": 463, "later": later });
        assert!(super::repeats(&click(1210.0, false), &click(1210.0, true)) && !super::repeats(&click(1210.0, false), &click(1260.0, true)));
        let key = |k: &str| json!({ "do": "press", "keys": k });
        assert!(super::repeats(&key("Down"), &key("Down")) && !super::repeats(&key("Down"), &key("Enter")) && !super::repeats(&key("Down"), &click(1.0, false)));
        assert!(!super::repeats(&json!({ "do": "click", "x": 5, "y": 5, "button": "right" }), &json!({ "do": "click", "x": 5, "y": 5 })));
    }
    #[test]
    fn every_word_of_the_user_is_noticed() {
        let folder = std::env::temp_dir().join(format!("tephra-spoke-{}", std::process::id())).join("v1");
        fs::create_dir_all(&folder).unwrap();
        for file in ["spoke", "talks"] {
            let file = folder.with_file_name(file);
            stamp(&file).unwrap();
            let first = fs::metadata(&file).unwrap().modified().unwrap();
            sleep(Duration::from_millis(60));
            stamp(&file).unwrap();
            assert!(fs::metadata(&file).unwrap().modified().unwrap() > first, "a second time counts, too");
        }
        let told = SystemTime::now();
        sleep(Duration::from_millis(60));
        assert!(talks(&folder) && !unread(spoke(&folder), told));
        stamp(&folder.with_file_name("spoke")).unwrap();
        assert!(unread(spoke(&folder), told));
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
    #[test]
    fn a_window_on_another_screen_is_told() {
        let all = [[0, 0, 3840, 2160], [3840, -300, 2160, 3840]];
        assert_eq!((elsewhere([3836, 0, 2179, 1930], &all), elsewhere([0, 26, 3840, 2100], &all), elsewhere([-9000, 0, 10, 10], &all), elsewhere([0, 0, 800, 600], &all[..1])), (Some(2), None, None, None));
    }
    #[test]
    fn many_files_are_deleted_only_after_a_plain_yes() {
        for w in ["Yes.", "Yeah, go ahead.", "Yes, delete all of them.", "Delete them.", "Sure, do it.", "Okay."] { assert!(agrees(w), "{w}"); }
        for w in ["Wait, wait, wait, wait, wait, wait, wait. Just delete. Just close the window.", "as well as the downloads in File Explorer.", "No, don't delete it.", "Close the window.", "Yes, but not the folders.", "Go into the recycle bin.", "Thank you.", ""] { assert!(!agrees(w), "{w}"); }
    }
    #[test]
    fn work_in_the_own_window_names_the_setting_that_does_it() {
        let after = |tool: &str, names: &[&str], said: &str| by_tool(tool, names.iter().map(|n| n.to_string()).collect(), Ok(json!([{ "type": "image" }, { "type": "text", "text": said }]))).unwrap()[1]["text"].as_str().unwrap().to_string();
        let list = "In Tephra, with the middle of each in the last picture. Use them by name with use_control.\nbutton: \"Reasoning effort Thinking: high\" 500,690";
        assert_eq!(after("controls", &[], list), list, "that is always there");
        let volume = after("controls", &["volume"], &format!("{list}\nslider: \"Volume of the voice\" 800,414 = \"100\"\nedit: \"Volume of the voice value\" 869,414 = \"100\""));
        assert!(volume.starts_with("Unless the user asked you to click here, set \"talk back volume\" with") && volume.contains(list));
        // Only a part of the name was given, and the answer tells the whole one.
        assert!(after("use_control", &["volume"], "edit \"Volume of the voice value\" now holds \"200\". Screen 1").contains("\"talk back volume\""));
        assert!(after("click", &["the switch", "Start by voice"], "Screen 1").contains("\"start by voice\""));
        for names in [&["large microphone button", "Talk hands-free"][..], &["Close panel"], &["Share my mouse"]] { assert_eq!(after("click", names, "Screen 1"), "Screen 1"); }
        assert_eq!(by_tool("click", vec!["Talk back".into()], Err("It was not clicked".into())), Err("It was not clicked".into()));
    }
    #[test]
    fn a_window_of_any_size_fills_the_same_picture() {
        use super::Frame;
        // The middle of a window is the middle of its picture, on any screen and in any size.
        for area in [[0, 0, 3096, 1787], [3900, -200, 1192, 841], [3900, 100, 1206, 965], [10, 10, 356, 200], [-1440, 0, 1440, 2560]] {
            let f = Frame::around(area);
            assert_eq!((f.wide, f.high), if area[3] > area[2] { (900, 1600) } else { (1600, 900) });
            let real = |x: f64, y: f64| ((f.x + x * f.scale).round() as i32, (f.y + y * f.scale).round() as i32);
            let middle = real(f.wide as f64 / 2.0, f.high as f64 / 2.0);
            assert!((middle.0 - area[0] - area[2] / 2).abs() <= 1 && (middle.1 - area[1] - area[3] / 2).abs() <= 1);
            assert!(real(0.0, 0.0).0 <= area[0] + 1 && real(0.0, 0.0).1 <= area[1] + 1 && real(f.wide as f64, f.high as f64).0 >= area[0] + area[2] - 1);
        }
        // The same shape in another size: every point stays where it was.
        let at = |a: [i32; 4], x: f64, y: f64| { let f = Frame::around(a); ((a[2] as f64 * x + a[0] as f64 - f.x) / f.scale, (a[3] as f64 * y + a[1] as f64 - f.y) / f.scale) };
        let (one, two) = (at([0, 0, 2000, 1200], 0.3, 0.7), at([500, 90, 1000, 600], 0.3, 0.7));
        assert!((one.0 - two.0).abs() < 0.01 && (one.1 - two.1).abs() < 0.01);
    }
    #[test]
    fn a_smaller_picture_keeps_its_places_and_colors() {
        // Left half blue, right half red, as blue, green, red and nothing.
        let raw: Vec<u8> = (0..90).flat_map(|_| (0..160).flat_map(|x| if x < 80 { [200, 0, 0, 0] } else { [0, 0, 200, 0] })).collect();
        let p = super::resized(&raw, 160, 90, 70, 40).unwrap();
        assert_eq!((p.dimensions(), p.get_pixel(5, 39).0, p.get_pixel(69, 0).0), ((70, 40), [0, 0, 200], [200, 0, 0]));
        assert_eq!(super::resized(&raw, 160, 90, 160, 90).unwrap().get_pixel(159, 89).0, [200, 0, 0]);
        assert_eq!(super::resized(&raw, 160, 90, 320, 180).unwrap().dimensions(), (320, 180));
        assert!(super::resized(&raw, 161, 90, 70, 40).is_none());
    }
    #[test]
    fn a_message_not_read_yet_comes_before_the_next_action() {
        use super::{unread, Duration, SystemTime};
        let told = SystemTime::now();
        assert!(!unread(None, told) && !unread(Some(told - Duration::from_secs(1)), told));
        assert!(unread(Some(told + Duration::from_millis(5)), told));
    }
    #[test]
    fn a_message_holds_the_hands_until_it_was_read() {
        use super::{heard, spoken, waiting, were_read};
        let folder = std::env::temp_dir().join(format!("tephra-heard-{}", std::process::id())).join("v");
        fs::create_dir_all(&folder).unwrap();
        let held = || { sleep(Duration::from_millis(30)); unread(spoke(&folder), heard(&folder).unwrap_or(SystemTime::UNIX_EPOCH)) };
        let say = |words: &str, moment: &str| { sleep(Duration::from_millis(30)); spoken(&folder, "a", words, moment).unwrap(); };
        let ids = || waiting("a").into_iter().map(|w| w.0).collect::<Vec<_>>();
        say("one", "before");
        say("two", "before");
        assert!(held() && waiting("b").is_empty());
        // The first was read, the second still waits.
        were_read(&ids()[..1]);
        assert!(held());
        were_read(&ids());
        assert!(!held());
        // Handed over only once it was read: nothing new.
        say("two", "after");
        assert!(!held());
        // One that could not be handed over holds nothing up, nor does one from before a new turn.
        say("three", "before");
        assert!(held());
        say("three", "never");
        assert!(!held());
        say("four", "before");
        say("", "never");
        assert!(!held() && ids().is_empty());
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
    #[test]
    fn a_window_is_known_by_the_name_of_its_program() {
        use super::fits_app;
        for (title, program, words, rank) in [
            ("github-traffic-20261230.csv - Excel", "excel.exe", "excel", Some(1)),
            ("github-traffic-20261230.csv - Excel", "excel.exe", "microsoft excel", Some(1)),
            ("Home - File Explorer", "explorer.exe", "file explorer", Some(1)),
            ("Untitled - Paint", "mspaint.exe", "ms paint", Some(1)),
            ("Untitled - Paint", "mspaint.exe", "mspaint", Some(1)),
            ("Muse-Resume.docx  -  Compatibility Mode - Word", "winword.exe", "microsoft word", Some(1)),
            ("Calculator", "applicationframehost.exe", "calculator", Some(0)),
            ("Balatro 1.0", "love.exe", "balatro", Some(2)),
            ("News - Google Chrome", "chrome.exe", "google chrome", Some(1)),
            ("News - Personal - Microsoft\u{200b} Edge", "msedge.exe", "microsoft edge", Some(1)),
            // A page about a program is not the program, however it is asked for.
            ("Microsoft Excel Tutorial - Google Chrome", "chrome.exe", "excel", None),
            ("Microsoft Excel Tutorial - Google Chrome", "chrome.exe", "microsoft excel", None),
            ("Excel Tutorial - Microsoft\u{200b} Edge", "msedge.exe", "excel", None),
            ("Excel \u{2014} Mozilla Firefox", "firefox.exe", "excel", None),
            ("Program Manager", "", "explorer", None),
            ("Phone list", "msedge.exe", "edge", Some(3)),
            ("Phone list", "msedge.exe", "microsoft edge", Some(3)),
            ("Phone list", "msedge.exe", "chrome", None),
            ("Anything", "x.exe", "", None),
        ] { assert_eq!(fits_app(title, program, words), rank, "{words} in {title}"); }
    }
    #[test]
    fn a_text_cut_short_says_where_it_ends() {
        use super::{cut_short, PARTLY};
        let said = cut_short("Dear Anna,\r\nthank you", 15, false);
        assert!(said.starts_with(PARTLY) && said.contains("15 of 20 characters") && said.contains("Anna,\\nthan\""), "{said}");
        assert!(!cut_short("abc", 0, false).contains("emptied") && cut_short("abc", 0, true).contains("emptied"));
    }
    #[test]
    fn outcome_surfaces_root_error_over_not_run() {
        use super::{outcome_error, Fault, json};
        let mixed = json!({
            "results": [
                { "execution": { "status": "not_run" } },
                { "execution": { "status": "refused" }, "error": { "message": "focus lost" } }
            ]
        });
        assert_eq!(outcome_error(&mixed), Some(Fault::Refused("focus lost (refused)".into())));
        let bare = json!({
            "results": [{ "execution": { "status": "not_run" } }]
        });
        assert_eq!(outcome_error(&bare), Some(Fault::Refused("the target ignored or skipped the action (not_run)".into())));
        let partly = json!({
            "results": [{ "execution": { "status": "dispatched" } }, { "execution": { "status": "not_run" } }]
        });
        assert_eq!(outcome_error(&partly), Some(Fault::Broken("the target ignored or skipped the action (not_run)".into())));
        let after = json!({ "results": [{ "execution": { "status": "dispatched" } }, { "execution": { "status": "refused" } }] });
        assert!(matches!(outcome_error(&after), Some(Fault::Broken(_))));
        let ok = json!({
            "results": [{ "execution": { "status": "dispatched" } }]
        });
        assert_eq!(outcome_error(&ok), None);
    }
    #[test]
    fn an_action_says_where_it_goes() {
        use super::{aim, json, Aim};
        let click = json!({ "x": 5, "y": 6 });
        assert_eq!(aim("click", &click), Some(Aim::At(&click)));
        assert_eq!(aim("press", &json!({ "keys": "enter", "window": " Balatro " })), Some(Aim::Named("balatro".into())));
        assert_eq!(aim("press", &json!({ "keys": "enter" })), Some(Aim::Front));
        let list = json!({ "steps": [{ "do": "click", "x": 1, "y": 2 }, { "do": "type", "text": "a", "window": "b" }] });
        assert_eq!(aim("steps", &list), Some(Aim::At(&list["steps"][0])));
        for name in ["see", "wait", "work_in"] { assert_eq!(aim(name, &click), None); }
        assert_eq!(aim("steps", &json!({ "steps": [] })), None);
    }
    #[test]
    fn steps_checks_only_when_it_should() {
        use super::{check_step, json};
        let click = json!({ "do": "click", "x": 1, "y": 2 });
        let later = json!({ "do": "click", "x": 1, "y": 2, "later": true });
        let mv = json!({ "do": "move", "x": 1, "y": 2 });
        assert!(!check_step(0, &click, false));
        assert!(!check_step(1, &later, false));
        assert!(!check_step(1, &click, true));
        assert!(!check_step(1, &mv, false));
        assert!(check_step(1, &click, false));
    }
    /// More goes into one batch now, so a message that comes up in between must not get what was meant for the window below.
    #[test]
    fn a_window_that_opens_in_between_is_looked_at_first() {
        use super::{closes, json, unforeseen};
        assert!(unforeseen(0, 7, false, false) && unforeseen(5, 7, false, false), "a message, or a question after a dialog");
        assert!(!unforeseen(7, 7, false, false) && !unforeseen(7, 0, false, false), "the dialog in the picture, or one that has gone");
        assert!(!unforeseen(0, 7, true, false) && !unforeseen(0, 7, false, true), "ctrl+t opens one, or the model expects it");
        for (step, does) in [(json!({ "do": "press", "keys": "Enter" }), true), (json!({ "do": "press", "keys": "esc" }), true), (json!({ "do": "use", "name": "Save" }), true), (json!({ "do": "press", "keys": "ctrl+enter" }), false), (json!({ "do": "press", "keys": "tab" }), false), (json!({ "do": "type", "text": "x" }), false)] { assert_eq!(closes(&step), does, "{step}"); }
    }
    /// The window for saving of a small Notepad filled the whole screen, and its picture was an empty part of it (2026-12-31).
    #[test]
    fn a_dialog_larger_than_its_window_is_told() {
        use super::cut_off;
        assert!(cut_off([0, 0, 3840, 2088], [300, 200, 1502, 869]) && cut_off([1500, 200, 800, 500], [300, 200, 1502, 869]));
        assert!(!cut_off([500, 400, 600, 400], [300, 200, 1502, 869]) && !cut_off([-8, -8, 3856, 2104], [-11, -11, 3862, 2110]));
        assert!(!cut_off([295, 195, 1512, 879], [300, 200, 1502, 869]), "a few pixels of its edge do not count");
    }
    #[test]
    fn a_stroke_with_a_save_after_it_is_still_the_stroke() {
        use super::{json, stroke_of};
        let (drag, save, undo) = (json!({ "do": "drag", "x": 1 }), json!({ "do": "press", "keys": "ctrl+s" }), json!({ "do": "press", "keys": "ctrl+z" }));
        assert_eq!(stroke_of(&[drag.clone(), save.clone()]), Some(&drag));
        assert_eq!(stroke_of(&[save.clone(), drag.clone()]), Some(&drag));
        assert!(stroke_of(&[drag.clone(), undo]).is_none() && stroke_of(&[save]).is_none() && stroke_of(&[]).is_none());
    }
    #[test]
    fn steps_settles_only_when_needed() {
        use super::{json, settle_after_chunk};
        let click = json!({ "do": "click", "x": 1, "y": 2 });
        let later = json!({ "do": "click", "x": 3, "y": 4, "later": true });
        let ty = json!({ "do": "type", "text": "hi" });
        let pr = json!({ "do": "press", "keys": "enter" });
        assert!(!settle_after_chunk(&[click.clone(), click.clone()], 1));
        assert!(settle_after_chunk(&[click.clone(), later], 1));
        assert!(settle_after_chunk(&[click.clone(), ty], 1));
        assert!(settle_after_chunk(&[click.clone(), pr], 1));
        assert!(settle_after_chunk(&[click], 1));
    }
    /// On 3.2.0 these were refused without a window, and a model lost 45 seconds.
    #[test]
    fn sound_needs_no_window() {
        use super::{sound::Wish, sounds};
        for a in [json!({ "keys": "volume_up" }), json!({ "keys": "volumeup", "window": "" }), json!({ "keys": "volume_up", "window": "no such window" })] { assert_eq!(sounds("press", &a), Some(vec![Wish::By(10)])); }
        assert_eq!(sounds("press", &json!({ "keys": "volume 30" })), Some(vec![Wish::To(30)]));
        let up = json!({ "do": "press", "keys": "volume_up" });
        assert_eq!(sounds("steps", &json!({ "steps": [up, up, up] })).map(|l| l.len()), Some(3));
        // With other steps among them each is carried out in its turn.
        assert_eq!(sounds("steps", &json!({ "steps": [up, { "do": "press", "keys": "enter" }] })), None);
        for (name, a) in [("press", json!({ "keys": "ctrl+s" })), ("press", json!({})), ("type", json!({ "text": "volume_up", "window": "a" })), ("steps", json!({ "steps": [] })), ("steps", json!({ "steps": [{ "do": "type", "text": "mute", "keys": "mute" }] }))] { assert_eq!(sounds(name, &a), None, "{a}"); }
    }
    /// With sharing off, neither the window in front nor a program that wants the real mouse gets it.
    #[test]
    fn the_users_mouse_is_theirs_unless_they_share_it() {
        use super::{allowed, can_front_mouse, front, quiet::Way};
        for w in [Way::Plain, Way::Held, Way::Real] {
            assert!(allowed(w, false) != Way::Real);
            assert_eq!(allowed(w, true), w);
        }
        let window = front();
        let r = super::place(window);
        assert!(!can_front_mouse(false, window, (r[0] + r[2] / 2, r[1] + r[3] / 2), None));
        // Every call that moves it stands behind that question.
        let code = include_str!("computer.rs").split("#[cfg(test)]").next().unwrap();
        let lines: Vec<&str> = code.lines().collect();
        let moves: Vec<usize> = (0..lines.len()).filter(|n| lines[*n].contains("quiet::front_") && !lines[*n].contains("quiet::front_press(")).collect();
        assert_eq!(moves.len(), 4);
        for n in moves { assert!(lines[n - 4..n].iter().any(|l| l.contains("can_front_mouse(share,")), "line {} moves the user's mouse unasked", n + 1); }
        assert!(!pointer::Choice::default().share);
        // Keys on the real keyboard are no movement of it. They wait for the user's hands, and only ones that move something are.
        let presses: Vec<usize> = (0..lines.len()).filter(|n| lines[*n].contains("quiet::front_press(")).collect();
        assert_eq!(presses.len(), 2);
        for n in presses { let near = lines[n.saturating_sub(12)..=n].join(" "); assert!((near.contains("front() ") || near.contains("lingering")) && near.contains("RESTS"), "line {} presses keys unasked", n + 1); }
        let keys = include_str!("quiet.rs").split("pub fn front_press").nth(1).unwrap().split(concat!("\n", "}")).next().unwrap();
        assert!(keys.contains("INPUT_KEYBOARD") && !keys.contains("INPUT_MOUSE") && !keys.contains("SetCursorPos"));
        assert!(super::MOVES.iter().all(|k| !["enter", "space", "delete", "escape"].contains(k)));
    }
    #[test]
    fn user_active_only_when_front_inside_and_recent() {
        use super::{user_active, USER_IDLE_MS};
        let r = [100, 200, 800, 600];
        assert!(user_active(true, (200, 300), r, 500));
        assert!(!user_active(false, (200, 300), r, 500));
        assert!(!user_active(true, (50, 300), r, 500));
        assert!(!user_active(true, (200, 300), r, USER_IDLE_MS));
        assert_eq!(5u32.wrapping_sub(u32::MAX - 10), 16);
    }
    #[test]
    fn idle_since_ignores_own_input_and_wraps() {
        use super::idle_since;
        assert_eq!(idle_since(1050, 1000, Some(1000)), u32::MAX);
        assert_eq!(idle_since(1050, 1005, Some(1000)), 45);
        assert_eq!(idle_since(1050, 1000, None), 50);
        assert_eq!(idle_since(5, u32::MAX - 10, None), 16);
    }

    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW};
    /// Needs the controller in a folder of its own, named by CONTROLLER. It only starts it and uses nothing.
    #[test]
    #[ignore]
    fn the_controller_starts_beside_the_overlay() {
        let (over, shown) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (stop, up) = (over.clone(), shown.clone());
        let windows = std::thread::spawn(move || {
            for n in 0..2 { unsafe { let w = crate::readout::show::window(); SetWindowPos(w as _, HWND_TOPMOST, 300, 300 + n * 200, 400, 200, SWP_NOACTIVATE | SWP_SHOWWINDOW); } }
            up.store(true, Ordering::Relaxed);
            while !stop.load(Ordering::Relaxed) { crate::readout::show::rest(Duration::from_millis(100)); }
        });
        while !shown.load(Ordering::Relaxed) { sleep(Duration::from_millis(10)); }
        let began = Instant::now();
        let started = Controller::start(Path::new(&std::env::var("CONTROLLER").unwrap()));
        println!("STARTED {:.1}s {:?}", began.elapsed().as_secs_f32(), started.as_ref().map(|_| ()).map_err(|e| e.clone()));
        over.store(true, Ordering::Relaxed);
        windows.join().unwrap();
        started.unwrap().stop();
        assert!(began.elapsed() < Duration::from_secs(15));
    }
}
