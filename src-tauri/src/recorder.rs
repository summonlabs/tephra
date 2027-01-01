//! Watches the user do a task once, so that the model can do it later. What was done is written down by `lessons.rs`.
//!
//! It runs only between a clear start and end, and only while its mark stands at the top of every screen. It has no hook in the
//! keyboard: letters are never looked at, only Enter, Esc, Delete, the F keys, and keys pressed together with Ctrl or Alt. What went into a
//! field is read from the field itself, and only if Windows says what kind of field that is and that it is not for a password.
use crate::{computer, lessons::{self, Deed, Notes, Shot, Thing, Window}, patch::Patch, quiet, readout::show, windows as places};
use serde_json::{json, Value};
use std::{cell::RefCell, collections::HashMap};
use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc, Mutex};
use std::thread::{sleep, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{ipc::Channel, AppHandle};
use windows::Win32::{Foundation::{HWND, POINT}, System::{Com::*, Variant::VARIANT}, UI::Accessibility::*};
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::{GetAsyncKeyState, GetDoubleClickTime, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RMENU, VK_RWIN, VK_SHIFT}, WindowsAndMessaging::*};

/// It ends by itself after this long, after this long without anything new, and after this many steps, so that nobody is watched
/// who has forgotten about it.
const LONGEST: Duration = Duration::from_secs(30 * 60);
const IDLE: Duration = Duration::from_secs(5 * 60);
const MOST: usize = 300;
/// The most of a document that is compared. In a longer one it is not known what was written.
const READ: i32 = 20_000;
/// A mouse that moved further than this while its button was down has dragged something.
const DRAGGED: i32 = 10;
/// After Enter a field may show something else than was typed, such as the whole address of a page.
const CALM: Duration = Duration::from_millis(1500);

type Point = (i32, i32);
/// What is known of the user's hands.
#[derive(Debug, PartialEq)]
enum Input { Down { at: Point, right: bool }, Up { at: Point }, Keys(String) }

struct Run { name: String, ends: Arc<AtomicBool>, notes: Arc<Mutex<Notes>>, hands: Vec<JoinHandle<()>> }
static RUN: Mutex<Option<Run>> = Mutex::new(None);
static EVENTS: Mutex<Option<Channel<Value>>> = Mutex::new(None);
/// Whether the microphone is open, so that a spoken "done" is heard.
static HEARS: AtomicBool = AtomicBool::new(false);
fn tell(what: Value) { if let Some(c) = EVENTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { let _ = c.send(what); } }
fn stands(name: &str, over: bool, why: &str, notes: &Notes) -> Value {
    json!({ "state": if over { "over" } else { "watching" }, "name": name, "why": why, "steps": notes.deeds.len(), "last": notes.deeds.last().map(|d| d.1.words()).unwrap_or_default() })
}

/// The keys that are looked at by themselves. None of them writes a letter.
const PLAIN: [(u16, &str); 15] = [(13, "enter"), (27, "esc"), (46, "delete"), (112, "f1"), (113, "f2"), (114, "f3"), (115, "f4"), (116, "f5"), (117, "f6"), (118, "f7"), (119, "f8"), (120, "f9"), (121, "f10"), (122, "f11"), (123, "f12")];
/// Which key was pressed just now, from what is down. Letters and digits are only asked for while Ctrl or Alt is held, and not with the
/// right Alt key, which writes signs such as @ on many keyboards. Keys with the Windows key belong to Windows.
#[derive(Default)]
struct Keys { held: Vec<u16> }
impl Keys {
    fn look(&mut self, down: &dyn Fn(u16) -> bool) -> Option<String> {
        let (ctrl, alt, shift) = (down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT));
        let (own, writes) = (down(VK_LWIN) || down(VK_RWIN), down(VK_RMENU));
        let together = (ctrl || alt) && !writes;
        let mut now: Vec<(u16, String)> = PLAIN.iter().filter(|(k, _)| down(*k)).map(|(k, n)| (*k, n.to_string())).collect();
        if together { now.extend((b'A'..=b'Z').chain(b'0'..=b'9').filter(|k| down(*k as u16)).map(|k| (k as u16, (k as char).to_ascii_lowercase().to_string()))); }
        let new = now.iter().find(|(k, _)| !self.held.contains(k)).map(|(_, n)| n.clone());
        self.held = now.into_iter().map(|(k, _)| k).collect();
        let key = new.filter(|_| !own)?;
        let with: String = [(together && ctrl, "ctrl+"), (together && alt, "alt+"), (shift, "shift+")].iter().filter(|w| w.0).map(|w| w.1).collect();
        Some(with + &key)
    }
}

/// Looks again and again at the buttons of the mouse and at those keys. Asking takes nothing away from the program in front.
fn listen(ends: Arc<AtomicBool>, send: mpsc::Sender<Input>) {
    let down = |k: u16| unsafe { GetAsyncKeyState(k as i32) } < 0;
    // Windows tells which button is down, not which one was made the main one.
    let (main, other) = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 { (VK_RBUTTON, VK_LBUTTON) } else { (VK_LBUTTON, VK_RBUTTON) };
    let mut keys = Keys::default();
    // What is down already was pressed before.
    let _ = keys.look(&down);
    let mut was = [down(main), down(other)];
    while !ends.load(Ordering::Relaxed) {
        for (n, button) in [main, other].into_iter().enumerate() {
            let now = down(button);
            if now != was[n] {
                let at = cursor();
                if send.send(if now { Input::Down { at, right: n == 1 } } else { Input::Up { at } }).is_err() { return; }
            }
            was[n] = now;
        }
        if let Some(k) = keys.look(&down) { if send.send(Input::Keys(k)).is_err() { return; } }
        sleep(Duration::from_millis(6));
    }
}
fn cursor() -> Point {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p); }
    (p.x, p.y)
}

/// Whether what is in a field may be known.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Guard { Open, Secret, Unknown }
/// Something that was found at a point: by its name, or without one.
struct Spot { e: IUIAutomationElement, thing: Thing, kind: UIA_CONTROLTYPE_ID, usable: bool }
/// The field with the cursor, and what it held when the cursor came.
struct Held { e: IUIAutomationElement, thing: Thing, window: Window, guard: Guard, document: bool, cell: bool, before: String, now: String, formula: String, told: bool, looked: Instant, calm: Option<Instant> }
struct Pressed { at: Point, right: bool, window: Window, spot: Option<Spot>, shot: Option<Shot>, place: String }
/// Whose window it is.
enum Whose { Task(Window), Private(Window), Nobodys }

struct Eyes {
    uia: IUIAutomation,
    walk: IUIAutomationTreeWalker,
    notes: Arc<Mutex<Notes>>,
    held: Option<Held>,
    /// What the mouse is over, found before it is clicked: a menu may be gone by the time one asks.
    hover: Option<(Point, usize, Instant, Option<Spot>)>,
    pressed: Option<Pressed>,
    /// The last click: when, where, and in which window.
    clicked: Option<(Instant, Point, usize)>,
    /// When something was written down last.
    news: Instant,
    shots: usize,
    /// Which windows of a browser are private, by window and title, and when that was found out.
    told: RefCell<HashMap<(usize, String), (Instant, bool)>>,
    /// In a test, the window that stands for the one in front.
    stage: Option<usize>,
}

const USED: [UIA_CONTROLTYPE_ID; 18] = [UIA_ButtonControlTypeId, UIA_SplitButtonControlTypeId, UIA_HyperlinkControlTypeId, UIA_MenuItemControlTypeId, UIA_TabItemControlTypeId, UIA_ListItemControlTypeId, UIA_TreeItemControlTypeId,
    UIA_DataItemControlTypeId, UIA_HeaderItemControlTypeId, UIA_CheckBoxControlTypeId, UIA_RadioButtonControlTypeId, UIA_ComboBoxControlTypeId, UIA_EditControlTypeId, UIA_SpinnerControlTypeId, UIA_SliderControlTypeId, UIA_DocumentControlTypeId, UIA_CalendarControlTypeId, UIA_AppBarControlTypeId];
const FIELDS: [UIA_CONTROLTYPE_ID; 5] = [UIA_EditControlTypeId, UIA_ComboBoxControlTypeId, UIA_SpinnerControlTypeId, UIA_DataItemControlTypeId, UIA_DocumentControlTypeId];
/// What moves or sizes a window or what it shows, and is no step of a task.
const FRAMES: [UIA_CONTROLTYPE_ID; 4] = [UIA_ScrollBarControlTypeId, UIA_ThumbControlTypeId, UIA_TitleBarControlTypeId, UIA_SeparatorControlTypeId];

fn web(root: usize) -> bool { let c = quiet::class(root).to_lowercase(); c.contains("chrome") || c.contains("mozilla") }
fn console(root: usize) -> bool { ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS", "PseudoConsoleWindow"].contains(&quiet::class(root).as_str()) }
fn whole(window: usize) -> usize { unsafe { GetAncestor(window as _, GA_ROOT) as usize } }
/// About where in a window a point is, in words.
fn part_of([left, top, wide, high]: [i32; 4], (x, y): Point) -> String {
    let third = |n: i32, all: i32| (n.max(0) * 3 / all.max(1)).min(2) as usize;
    let (down, across) = (third(y - top, high), third(x - left, wide));
    if (down, across) == (1, 1) { return "middle".into(); }
    format!("{} {}", ["upper", "middle", "lower"][down], ["left", "middle", "right"][across])
}
/// Whether a formula was read while it was still being typed.
fn finished(formula: &str) -> bool { formula.len() > 1 && formula.matches('(').count() == formula.matches(')').count() && !formula.ends_with(['+', '-', '*', '/', ',', ';', ':', '&']) }

impl Eyes {
    fn new(notes: Arc<Mutex<Notes>>) -> Option<Self> {
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            // A program that does not answer must not hold up the rest for long.
            if let Ok(two) = windows_core::Interface::cast::<IUIAutomation2>(&uia) { let _ = (two.SetAutoSetFocus(false), two.SetConnectionTimeout(700), two.SetTransactionTimeout(700)); }
            let walk = uia.ControlViewWalker().ok()?;
            Some(Eyes { uia, walk, notes, held: None, hover: None, pressed: None, clicked: None, news: Instant::now(), shots: 0, told: RefCell::default(), stage: None })
        }
    }
    fn front(&self) -> usize { self.stage.unwrap_or_else(|| unsafe { GetForegroundWindow() as usize }) }
    fn note(&mut self, window: &Window, deed: Deed) {
        self.notes.lock().unwrap_or_else(|e| e.into_inner()).add(window, deed);
        self.news = Instant::now();
    }
    /// Tephra itself, the taskbar and the desktop are not part of a task, and some programs are never looked into.
    fn whose(&self, root: usize) -> Whose {
        if root == 0 || computer::owner(root) == std::process::id() && self.stage.is_none() || places::system(&quiet::class(root)) { return Whose::Nobodys; }
        let title = |w: usize| Some(computer::title(w)).filter(|t| t != computer::NO_TITLE).unwrap_or_default();
        // A menu or a list that opens is a window of its own without a name. It belongs to the one it lies over.
        let (mut id, front) = (root, self.front());
        if title(root).is_empty() && front != 0 && computer::owner(front) == computer::owner(root) { id = front; }
        let w = Window { id, program: computer::program(id), title: title(id) };
        let private = if lessons::browser(&w.program) { self.private(root) } else { lessons::private_window(&w.program, &w.title, None) };
        // Not even the title of such a window is kept.
        if private { Whose::Private(Window { id, ..Window::default() }) } else { Whose::Task(w) }
    }
    /// Whether a window of a browser is a private one. What it opens, such as the window for saving a file, is as private as itself.
    fn private(&self, root: usize) -> bool {
        let mut top = root;
        for _ in 0..6 {
            let up = unsafe { GetWindow(top as _, GW_OWNER) } as usize;
            if up == 0 || computer::owner(up) != computer::owner(root) { break; }
            top = up;
        }
        let key = (top, computer::title(top));
        // A window never turns into a private one or back. One that could not be told may only have been busy, or have shown a question.
        if let Some((at, private)) = self.told.borrow().get(&key) { if at.elapsed() < if *private { Duration::from_millis(500) } else { Duration::from_secs(60) } { return *private; } }
        let private = lessons::private_window(&computer::program(top), &key.1, unsafe { self.spoken(top) }.as_deref());
        self.told.borrow_mut().insert(key, (Instant::now(), private));
        private
    }
    /// The name a browser built on Chromium gives to its window for screen readers. For the window itself Windows answers with the title, which
    /// proves nothing; the browser's own answer is the part right below it. Seen in Edge 159, Chrome and Brave, in ordinary and private windows.
    unsafe fn spoken(&self, window: usize) -> Option<String> {
        let walk = self.uia.RawViewWalker().ok()?;
        let mut part = walk.GetFirstChildElement(&self.uia.ElementFromHandle(HWND(window as _)).ok()?).ok();
        for _ in 0..20 {
            let e = part?;
            if e.CurrentClassName().is_ok_and(|c| c.to_string().ends_with("BrowserRootView")) && e.CurrentFrameworkId().is_ok_and(|f| f.to_string() == "Chrome") { return e.CurrentName().ok().map(|n| n.to_string()); }
            part = walk.GetNextSiblingElement(&e).ok();
        }
        None
    }
    unsafe fn same(&self, a: &IUIAutomationElement, b: &IUIAutomationElement) -> bool { self.uia.CompareElements(a, b).is_ok_and(|s| s.as_bool()) }
    unsafe fn name(e: &IUIAutomationElement) -> String {
        let line = |s: windows_core::BSTR| s.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        // The same order as in the list the model gets, so that it finds the thing by this name.
        e.CurrentName().map(line).ok().filter(|n| !n.is_empty()).or_else(|| e.CurrentHelpText().map(line).ok()).unwrap_or_default()
    }
    /// The row, group or menu around something, which tells one Edit button from the next.
    unsafe fn within(&self, e: &IUIAutomationElement, own: &str) -> String {
        const AROUND: [UIA_CONTROLTYPE_ID; 7] = [UIA_ListItemControlTypeId, UIA_DataItemControlTypeId, UIA_TreeItemControlTypeId, UIA_GroupControlTypeId, UIA_ToolBarControlTypeId, UIA_MenuControlTypeId, UIA_HeaderItemControlTypeId];
        let mut at = e.clone();
        for _ in 0..5 {
            let Ok(up) = self.walk.GetParentElement(&at) else { break };
            let kind = up.CurrentControlType().unwrap_or_default();
            if AROUND.contains(&kind) { let n = Self::name(&up); if !n.is_empty() && n != own { return n; } }
            if kind == UIA_WindowControlTypeId || kind == UIA_DocumentControlTypeId { break; }
            at = up;
        }
        String::new()
    }
    unsafe fn thing(&self, e: &IUIAutomationElement, kind: UIA_CONTROLTYPE_ID) -> Thing {
        let name = Self::name(e);
        // A cell is known by its own name alone.
        let within = if [UIA_DataItemControlTypeId, UIA_MenuItemControlTypeId, UIA_DocumentControlTypeId].contains(&kind) { String::new() } else { self.within(e, &name) };
        Thing { kind: e.CurrentLocalizedControlType().map(|k| k.to_string()).unwrap_or_default(), name, within }
    }
    /// What a point belongs to. Words and pictures in a button are the button.
    unsafe fn at(&self, at: Point, root: usize) -> Option<Spot> {
        let first = self.uia.ElementFromPoint(POINT { x: at.0, y: at.1 }).ok()?;
        let mut e = first.clone();
        for _ in 0..5 {
            let kind = e.CurrentControlType().ok()?;
            if FRAMES.contains(&kind) { return Some(Spot { thing: Thing::default(), e, kind, usable: false }); }
            // A page in a browser is a document around everything.
            if kind == UIA_WindowControlTypeId || kind == UIA_DocumentControlTypeId && web(root) { break; }
            if USED.contains(&kind) {
                let up = self.walk.GetParentElement(&e).ok().and_then(|u| u.CurrentControlType().ok());
                if up == Some(UIA_ScrollBarControlTypeId) { return Some(Spot { thing: Thing::default(), e, kind: UIA_ScrollBarControlTypeId, usable: false }); }
                return Some(Spot { thing: self.thing(&e, kind), e, kind, usable: true });
            }
            let Ok(up) = self.walk.GetParentElement(&e) else { break };
            e = up;
        }
        let kind = first.CurrentControlType().ok()?;
        // Words that can be clicked are known by what they say. A frame or a canvas says nothing about the point.
        let says = [UIA_TextControlTypeId, UIA_ImageControlTypeId, UIA_CustomControlTypeId].contains(&kind);
        let thing = if says { self.thing(&first, kind) } else { Thing { kind: first.CurrentLocalizedControlType().map(|k| k.to_string()).unwrap_or_default(), ..Thing::default() } };
        Some(Spot { e: first, thing, kind, usable: false })
    }

    // ---- Fields

    /// Whether what is in a field may be read. If that cannot be found out, it may not.
    unsafe fn guard(&self, e: &IUIAutomationElement, kind: UIA_CONTROLTYPE_ID, thing: &Thing, root: usize) -> Guard {
        match e.CurrentIsPassword() { Ok(p) if p.as_bool() => return Guard::Secret, Ok(_) => {} Err(_) => return Guard::Unknown }
        let more = [e.CurrentAutomationId(), e.CurrentHelpText()].into_iter().flatten().map(|s| s.to_string()).collect::<Vec<_>>().join(" ");
        if lessons::private_name(&thing.name) || lessons::private_name(&more) { return Guard::Secret; }
        if !FIELDS.contains(&kind) || thing.name.trim().is_empty() || console(root) || kind == UIA_DocumentControlTypeId && web(root) { return Guard::Unknown; }
        Guard::Open
    }
    unsafe fn holds(e: &IUIAutomationElement, document: bool) -> Option<String> {
        let value = || e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|v| v.CurrentValue()).ok();
        let text = || e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).and_then(|t| t.DocumentRange()?.GetText(READ)).ok();
        if document { text().or_else(value) } else { value().or_else(text) }.map(|s| s.to_string())
    }
    unsafe fn focused(&self, front: usize) -> Option<IUIAutomationElement> {
        if self.stage.is_none() { return self.uia.GetFocusedElement().ok(); }
        // On a desktop that nobody sees no window is in front, and none has the focus of the whole PC.
        let root = self.uia.ElementFromHandle(HWND(front as _)).ok()?;
        let has = self.uia.CreatePropertyCondition(UIA_HasKeyboardFocusPropertyId, &VARIANT::from(true)).ok()?;
        root.FindFirst(TreeScope_Descendants, &has).ok().or_else(|| self.uia.ElementFromHandle(HWND(quiet::focus(front)? as _)).ok())
    }
    /// Follows the cursor from field to field, and what they hold.
    unsafe fn follow_focus(&mut self) {
        let front = self.front();
        let Whose::Task(window) = self.whose(front) else { self.leave(); return };
        let Some(e) = self.focused(front) else { return };
        if let Some(h) = &self.held {
            // Excel opens a window of its own over the cell that is written in.
            let inside = h.cell && e.CurrentNativeWindowHandle().is_ok_and(|w| { let c = quiet::class(w.0 as usize); c.starts_with("EXCEL") && c != "EXCEL7" });
            if inside || self.same(&h.e, &e) { self.look_again(false); return; }
        }
        self.leave();
        let mut e = e;
        for _ in 0..3 {
            let Ok(kind) = e.CurrentControlType() else { return };
            if FIELDS.contains(&kind) || console(front) {
                let (document, thing) = (kind == UIA_DocumentControlTypeId, self.thing(&e, kind));
                let guard = self.guard(&e, kind, &thing, whole(front));
                // The page itself is no field, and nothing is missed there.
                if document && web(front) { return; }
                let before = if guard == Guard::Open { Self::holds(&e, document).unwrap_or_default() } else { String::new() };
                self.held = Some(Held { e, thing, window, guard, document, cell: kind == UIA_DataItemControlTypeId, now: before.clone(), before, formula: String::new(), told: false, looked: Instant::now(), calm: None });
                return;
            }
            let Ok(up) = self.walk.GetParentElement(&e) else { return };
            e = up;
        }
    }
    /// What the field holds by now.
    unsafe fn look_again(&mut self, at_once: bool) {
        let Some(h) = self.held.as_mut() else { return };
        // A long document takes longer to read.
        if !at_once && h.looked.elapsed() < Duration::from_millis(if h.document { 500 } else { 50 }) { return; }
        h.looked = Instant::now();
        if h.guard != Guard::Open { return; }
        // A page can turn a field into one for a password at any time. Once it was one, it stays one.
        if !h.e.CurrentIsPassword().is_ok_and(|p| !p.as_bool()) {
            // One that is gone, as with a window that closed, cannot answer. What it held last counts.
            if h.e.CurrentIsPassword().is_ok() { h.guard = Guard::Secret; h.before.clear(); h.now.clear(); h.formula.clear(); }
            return;
        }
        if let Some(now) = Self::holds(&h.e, h.document) { h.now = now; }
        if h.cell { if let Some(f) = crate::ask::formula(h.window.id) { if f.starts_with('=') { h.formula = f; } } }
        if let Some(since) = h.calm { if since.elapsed() < CALM { h.before = h.now.clone(); } else { h.calm = None; } }
    }
    /// Writes down what went into the field with the cursor since the last time.
    unsafe fn flush(&mut self) {
        self.look_again(true);
        self.put_down();
    }
    unsafe fn put_down(&mut self) {
        let Some(h) = self.held.as_mut() else { return };
        let what = h.thing.clone();
        let deed = match h.guard {
            Guard::Secret if !h.told => Some(Deed::Secret(what)),
            Guard::Unknown if !h.told => Some(Deed::Unkept(what)),
            Guard::Open if h.now != h.before => {
                let full = |s: &str| s.encode_utf16().count() >= READ as usize;
                if h.document && (full(&h.before) || full(&h.now)) { Some(Deed::Unkept(what)) }
                else if h.document { Some(lessons::added(&h.before, &h.now)).filter(|t| !t.trim().is_empty()).map(|value| Deed::Put { what, value, copied: false, add: true }) }
                else {
                    // A cell shows what its formula comes to.
                    let value = if h.formula.is_empty() { h.now.clone() } else if finished(&h.formula) { h.formula.clone() } else { "= (a formula that was not read to its end)".into() };
                    Some(Deed::Put { what, value, copied: false, add: false })
                }
            }
            _ => None,
        };
        h.told = true;
        h.before = h.now.clone();
        let window = h.window.clone();
        if let Some(d) = deed { self.note(&window, d); }
    }
    unsafe fn leave(&mut self) {
        // A cell takes what was typed only once it is left.
        if self.held.as_ref().is_some_and(|h| h.cell) { sleep(Duration::from_millis(60)); }
        self.flush();
        self.held = None;
    }

    // ---- Hands

    unsafe fn hover(&mut self, at: Point) {
        if self.hover.as_ref().is_some_and(|h| h.2.elapsed() < Duration::from_millis(if h.0 == at { 400 } else { 50 })) { return; }
        let root = computer::root(at.0, at.1);
        let spot = if matches!(self.whose(root), Whose::Task(_)) { self.at(at, root) } else { None };
        self.hover = Some((at, root, Instant::now(), spot));
    }
    unsafe fn down(&mut self, at: Point, right: bool) {
        self.pressed = None;
        let root = computer::root(at.0, at.1);
        let window = match self.whose(root) {
            Whose::Nobodys => return self.flush(),
            Whose::Private(w) => { self.flush(); return self.note(&w, Deed::Gap); }
            Whose::Task(w) => w,
        };
        let near = |p: Point| (p.0 - at.0).abs() <= 3 && (p.1 - at.1).abs() <= 3;
        let spot = match self.hover.take() {
            Some((p, r, when, Some(s))) if near(p) && r == root && when.elapsed() < Duration::from_millis(900) => Some(s),
            _ => self.at(at, root),
        };
        let area = computer::inside(root);
        let within = at.0 >= area[0] && at.1 >= area[1] && at.0 < area[0] + area[2] && at.1 < area[1] + area[3];
        // The edge of the window.
        if spot.as_ref().is_some_and(|s| FRAMES.contains(&s.kind)) || !within && !spot.as_ref().is_some_and(|s| s.usable) { return self.flush(); }
        let mut shot = None;
        if spot.as_ref().is_none_or(|s| s.thing.name.is_empty()) {
            let scale = (area[2].max(area[3]) as f64 / 1600.0).max(1.0);
            let (wide, high) = ((40.0 * scale) as i32, (24.0 * scale) as i32);
            let pixels = computer::copy([at.0 - wide / 2, at.1 - high / 2, wide, high], wide, high);
            // Only what stands out from its ground can be found again.
            if Patch::new(pixels.clone(), wide as usize, high as usize).is_some() {
                self.shots += 1;
                let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                shot = Some(Shot { id: format!("{since}-{}", self.shots), program: computer::program(root), size: [area[2], area[3]], wide, high, pixels });
            }
        }
        // What was typed before the click comes before it, but not if the click is in the same field.
        let again = match (&self.held, &spot) { (Some(h), Some(s)) => self.same(&h.e, &s.e), _ => false };
        if !again {
            if self.held.as_ref().is_some_and(|h| h.cell) { sleep(Duration::from_millis(150)); }
            self.flush();
        }
        self.pressed = Some(Pressed { at, right, window, spot, shot, place: part_of(area, at) });
    }
    unsafe fn up(&mut self, at: Point) {
        let Some(p) = self.pressed.take() else { return };
        let named = |s: &Option<Spot>| s.as_ref().filter(|s| !s.thing.name.is_empty()).map(|s| s.thing.clone());
        let slider = p.spot.as_ref().filter(|s| s.kind == UIA_SliderControlTypeId && !s.thing.name.is_empty());
        if let Some(s) = slider {
            sleep(Duration::from_millis(120));
            let value = s.e.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).and_then(|v| v.CurrentValue());
            if let Ok(v) = value { return self.note(&p.window, Deed::Put { what: s.thing.clone(), value: v.to_string(), copied: false, add: false }); }
        }
        if (at.0 - p.at.0).abs().max((at.1 - p.at.1).abs()) > DRAGGED {
            // Marking a part of a text is seen by what comes next, such as ctrl+c.
            if p.spot.as_ref().is_some_and(|s| s.kind == UIA_EditControlTypeId || s.kind == UIA_DocumentControlTypeId || s.kind == UIA_TextControlTypeId) { return; }
            let root = computer::root(at.0, at.1);
            let to = if matches!(self.whose(root), Whose::Task(_)) { self.at(at, root) } else { None };
            return self.note(&p.window, Deed::Drag { from: named(&p.spot), to: named(&to) });
        }
        let twice = self.clicked.is_some_and(|(when, before, id)| when.elapsed() <= Duration::from_millis(GetDoubleClickTime() as u64) && id == p.window.id && (before.0 - at.0).abs() <= 4 && (before.1 - at.1).abs() <= 4);
        let count = if twice && !p.right { 2 } else { 1 };
        self.clicked = (!twice && !p.right).then_some((Instant::now(), at, p.window.id));
        let Some(what) = named(&p.spot) else {
            let kind = p.spot.map(|s| s.thing.kind).unwrap_or_default();
            let picture = p.shot.as_ref().map(|s| s.id.clone());
            if let Some(s) = p.shot { self.notes.lock().unwrap_or_else(|e| e.into_inner()).shots.push(s); }
            return self.note(&p.window, Deed::Look { picture, kind, place: p.place, count, right: p.right });
        };
        // A box counts by how it stands afterwards, not by that it was clicked.
        if let Some(t) = p.spot.as_ref().filter(|s| !p.right && s.usable).and_then(|s| s.e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).ok()) {
            sleep(Duration::from_millis(120));
            if let Ok(state) = t.CurrentToggleState() { return self.note(&p.window, Deed::Turn { what, on: state == ToggleState_On }); }
        }
        self.note(&p.window, Deed::Use { what, count, right: p.right });
    }
    unsafe fn keys(&mut self, keys: String) {
        let window = match self.whose(self.front()) { Whose::Nobodys => return, Whose::Private(w) => return self.note(&w, Deed::Gap), Whose::Task(w) => w };
        if let Some(h) = &self.held {
            let enter = keys == "enter";
            // What these do in a field shows in what it holds at the end.
            let writes = ["ctrl+a", "ctrl+z", "ctrl+y", "delete", "shift+enter"].contains(&keys.as_str());
            if writes || h.guard == Guard::Secret && !enter || enter && (h.cell || h.document && h.guard == Guard::Open) { return; }
        }
        if keys == "enter" {
            let typed = self.held.as_ref().map(|h| h.now.clone()).unwrap_or_default();
            self.look_again(true);
            // The program may have been quicker: a message that was sent is gone from its field already.
            if let Some(h) = self.held.as_mut() { if !h.now.starts_with(&typed) { h.now = typed; } }
            self.put_down();
            if let Some(h) = self.held.as_mut() { h.calm = Some(Instant::now()); }
        } else if keys != "ctrl+v" { self.flush(); }
        self.note(&window, Deed::Press(keys));
    }
    unsafe fn take(&mut self, input: Input) {
        match input { Input::Down { at, right } => self.down(at, right), Input::Up { at } => self.up(at), Input::Keys(k) => self.keys(k) }
    }
}

/// Finds out what the user's hands did, until it is to end. Then what is still in a field is written down as well.
fn follow(name: String, ends: Arc<AtomicBool>, notes: Arc<Mutex<Notes>>, inputs: mpsc::Receiver<Input>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let told = |over: bool, why: &str| tell(stands(&name, over, why, &notes.lock().unwrap_or_else(|e| e.into_inner())));
    let began = Instant::now();
    let mut why = "";
    if let Some(mut eyes) = Eyes::new(notes.clone()) {
        let mut said = usize::MAX;
        while !ends.load(Ordering::Relaxed) {
            unsafe {
                match inputs.recv_timeout(Duration::from_millis(15)) {
                    Ok(input) => eyes.take(input),
                    Err(mpsc::RecvTimeoutError::Timeout) => { eyes.follow_focus(); if eyes.pressed.is_none() { eyes.hover(cursor()); } }
                    Err(_) => break,
                }
            }
            let steps = notes.lock().unwrap_or_else(|e| e.into_inner()).deeds.len();
            if steps != said { said = steps; told(false, ""); }
            why = if began.elapsed() > LONGEST { "It ended by itself after 30 minutes." } else if eyes.news.elapsed() > IDLE { "It ended by itself, as nothing had been done for 5 minutes." } else if steps >= MOST { "It ended by itself after 300 steps." } else { "" };
            if !why.is_empty() { break; }
        }
        // What was done just before the end still counts.
        while let Ok(input) = inputs.try_recv() { unsafe { eyes.take(input); } }
        unsafe { eyes.leave(); }
    } else { why = "Windows did not say what is in its windows, so nothing was written down."; }
    ends.store(true, Ordering::Relaxed);
    told(true, why);
}

/// A dark plate with a red dot and words, already multiplied by how solid each pixel is.
fn plate(words: &str, letter: i32) -> (Vec<u8>, i32, i32) {
    let (letters, wide, high) = crate::pointer::words(words, letter);
    let (edge, dot) = (letter * 2 / 3, letter / 3);
    let (w, h) = (wide + 3 * edge + 2 * dot, high + edge);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h { for x in 0..w {
        // How far from the ends of the plate, which are half circles, and from the dot.
        let half = h as f64 / 2.0;
        let (px, py) = (x as f64 + 0.5, y as f64 + 0.5 - half);
        let plate = (half - (px - px.clamp(half, w as f64 - half)).hypot(py) + 0.5).clamp(0.0, 1.0) * 0.88;
        let red = (dot as f64 - (px - (edge + dot) as f64).hypot(py) + 0.5).clamp(0.0, 1.0);
        let (lx, ly) = (x - 2 * edge - 2 * dot, y - edge / 2);
        let light = if lx >= 0 && ly >= 0 && lx < wide && ly < high { letters[(ly * wide + lx) as usize] as f64 / 255.0 } else { 0.0 };
        let solid = plate.max(red).max(light);
        let mix = |c: f64, r: f64| ((24.0 * plate * (1.0 - red) + r * red) * (1.0 - light) + c * light).round() as u8;
        out.extend([mix(255.0, 60.0), mix(255.0, 60.0), mix(255.0, 235.0), (solid * 255.0).round() as u8]);
    } }
    (out, w, h)
}
/// What the mark says. Only what works right now may end it: a word is heard only while the microphone is open.
fn asks(steps: usize, hears: bool) -> String {
    format!("Tephra is watching: {steps} step{}. {} at the end.", if steps == 1 { "" } else { "s" }, if hears { "Say \u{201c}done\u{201d}" } else { "Press Done in Tephra" })
}
/// Shows on every screen that the user is watched. If that cannot be shown, nobody is.
fn mark(ends: Arc<AtomicBool>, notes: Arc<Mutex<Notes>>, shown: mpsc::Sender<bool>) {
    let mut windows: Vec<isize> = vec![];
    let (mut before, mut raised) = ((usize::MAX, vec![], false), Instant::now());
    while !ends.load(Ordering::Relaxed) {
        let now = (notes.lock().unwrap_or_else(|e| e.into_inner()).deeds.len(), computer::screens(), HEARS.load(Ordering::Relaxed));
        while windows.len() < now.1.len() {
            let w = show::window();
            if w == 0 { ends.store(true, Ordering::Relaxed); break; }
            windows.push(w);
        }
        if ends.load(Ordering::Relaxed) || now.1.is_empty() { break; }
        let anew = before != now;
        if anew {
            let words = asks(now.0, now.2);
            for (n, w) in windows.iter().enumerate() {
                let Some([left, top, wide, high]) = now.1.get(n) else { unsafe { ShowWindow(*w as _, SW_HIDE); } continue };
                let p = plate(&words, ((*wide).min(*high) / 54).clamp(16, 44));
                show::put(*w, &p, left + (wide - p.1) / 2, top + high / 180);
                unsafe { ShowWindow(*w as _, SW_SHOWNOACTIVATE); }
            }
            before = now;
        }
        // Another window that wants to be on top may have come over it.
        if anew || raised.elapsed() > Duration::from_secs(1) {
            raised = Instant::now();
            for w in &windows { unsafe { SetWindowPos(*w as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
        }
        if windows.iter().take(before.1.len()).any(|w| unsafe { IsWindowVisible(*w as _) } == 0) { break; }
        let _ = shown.send(true);
        show::rest(Duration::from_millis(100));
    }
    // Without the mark, nothing goes on.
    ends.store(true, Ordering::Relaxed);
    let _ = shown.send(false);
    for w in windows { unsafe { DestroyWindow(w as _); } }
}

// ---- What the window asks for.

/// Listens from now on, and learns how things stand, as a page that loads again does not know. The window says with it whether the user has
/// allowed this at all, and whether it hears them, and calls again when one of the two changes.
#[tauri::command]
pub fn watch_events(app: AppHandle, events: Channel<Value>, allowed: bool, hears: bool) -> Result<(), String> {
    HEARS.store(hears, Ordering::Relaxed);
    *EVENTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(events);
    let run = RUN.lock().unwrap_or_else(|e| e.into_inner());
    tell(run.as_ref().map_or(Value::Null, |r| stands(&r.name, r.ends.load(Ordering::Relaxed), "", &r.notes.lock().unwrap_or_else(|e| e.into_inner()))));
    lessons::allow(&lessons::folder(&app)?, allowed)
}
#[tauri::command(async)]
pub fn watch_start(name: String) -> Result<(), String> {
    let mut run = RUN.lock().unwrap_or_else(|e| e.into_inner());
    if run.as_ref().is_some_and(|r| !r.ends.load(Ordering::Relaxed)) { return Err("Tephra is watching already.".into()); }
    if let Some(old) = run.take() { for h in old.hands { let _ = h.join(); } }
    let (ends, notes): (Arc<AtomicBool>, Arc<Mutex<Notes>>) = Default::default();
    let (shows, shown) = mpsc::channel();
    let marking = { let (ends, notes) = (ends.clone(), notes.clone()); std::thread::spawn(move || mark(ends, notes, shows)) };
    if shown.recv_timeout(Duration::from_secs(3)) != Ok(true) {
        ends.store(true, Ordering::Relaxed);
        return Err("Tephra could not show on the screen that it watches, so it does not.".into());
    }
    let (send, inputs) = mpsc::channel();
    let hands = vec![marking,
        { let ends = ends.clone(); std::thread::spawn(move || listen(ends, send)) },
        { let (name, ends, notes) = (name.clone(), ends.clone(), notes.clone()); std::thread::spawn(move || follow(name, ends, notes, inputs)) }];
    *run = Some(Run { name, ends, notes, hands });
    Ok(())
}
/// Ends it. What was written down waits in memory until it is kept or thrown away.
#[tauri::command(async)]
pub fn watch_end() {
    let mut run = RUN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = run.as_mut() { r.ends.store(true, Ordering::Relaxed); for h in r.hands.drain(..) { let _ = h.join(); } }
}
#[tauri::command(async)]
pub fn watch_keep(app: AppHandle, name: String, day: String) -> Result<Value, String> {
    watch_end();
    let mut run = RUN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = run.as_ref() else { return Err("Tephra was not watching.".into()) };
    let kept = {
        let notes = r.notes.lock().unwrap_or_else(|e| e.into_inner());
        if notes.deeds.is_empty() { Ok(None) } else { lessons::keep(&lessons::folder(&app)?, if name.trim().is_empty() { &r.name } else { &name }, &day, &notes).map(|k| Some((k, notes.deeds.len()))) }
    };
    let ((name, text), steps) = match kept {
        Ok(Some(k)) => k,
        Ok(None) => { *run = None; tell(Value::Null); return Err("Nothing was written down, as nothing was done that Tephra could see.".into()); }
        // It is still there, for another try.
        Err(e) => return Err(e),
    };
    *run = None;
    tell(Value::Null);
    Ok(json!({ "name": name, "risky": lessons::risky(&text), "text": text, "steps": steps }))
}
#[tauri::command(async)]
pub fn watch_drop() {
    watch_end();
    *RUN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    tell(Value::Null);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_never_looked_at() {
        let asked = std::cell::RefCell::new(vec![]);
        let mut k = Keys::default();
        let mut press = |held: &[u16]| { asked.borrow_mut().clear(); k.look(&|key| { asked.borrow_mut().push(key); held.contains(&key) }) };
        assert_eq!(press(&[b'S' as u16]), None);
        assert!(!asked.borrow().iter().any(|k| (48..=57).contains(k) || (65..=90).contains(k)), "{:?}", asked.borrow());
        assert_eq!(press(&[13]).as_deref(), Some("enter"));
        assert_eq!(press(&[13]), None, "held down is one press");
        assert_eq!(press(&[]), None);
        assert_eq!(press(&[VK_CONTROL, VK_SHIFT]), None);
        assert_eq!(press(&[VK_CONTROL, VK_SHIFT, b'S' as u16]).as_deref(), Some("ctrl+shift+s"));
        assert_eq!(press(&[VK_MENU, 115]).as_deref(), Some("alt+f4"));
        // AltGr with Q writes @, and Windows reports it as Ctrl and Alt.
        assert_eq!(press(&[VK_CONTROL, VK_MENU, VK_RMENU, b'Q' as u16]), None);
        assert!(!asked.borrow().contains(&(b'Q' as u16)));
        assert_eq!(press(&[VK_LWIN, VK_CONTROL, b'V' as u16]), None, "that is for Windows");
    }
    #[test]
    fn the_mark_names_what_ends_it() {
        assert_eq!(asks(1, true), "Tephra is watching: 1 step. Say \u{201c}done\u{201d} at the end.");
        assert_eq!(asks(2, false), "Tephra is watching: 2 steps. Press Done in Tephra at the end.");
    }
    #[test]
    fn a_place_is_told_in_words() {
        let w = [100, 100, 900, 600];
        assert_eq!((part_of(w, (120, 110)), part_of(w, (550, 400)), part_of(w, (990, 690)), part_of(w, (550, 690))), ("upper left".into(), "middle".into(), "lower right".into(), "lower middle".into()));
    }
    #[test]
    fn a_formula_counts_only_when_it_is_whole() {
        assert!(finished("=SUM(B2:B8)") && finished("=B2*1.19"));
        assert!(!finished("=") && !finished("=SUM(B2:") && !finished("=SUM(B2:B8") && !finished("=B2+"));
    }
    #[test]
    fn the_mark_is_solid_and_has_its_dot() {
        let (p, w, h) = plate("Tephra is watching", 22);
        assert_eq!(p.len(), (w * h * 4) as usize);
        let at = |x: i32, y: i32| &p[((y * w + x) * 4) as usize..][..4];
        assert!(at(0, 0)[3] == 0 && at(w / 2, 1)[3] > 200, "round ends, solid middle");
        let dot = at(22 * 2 / 3 + 22 / 3, h / 2);
        assert!(dot[2] > 200 && dot[0] < 90 && dot[3] == 255, "{dot:?}");
    }

    /// A window with two fields, one for a password, a box to tick and a button. It is far from every screen.
    fn form() -> (usize, Vec<usize>) {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let none = std::ptr::null_mut();
            let w = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("STATIC").as_ptr(), wide("Order form").as_ptr(), WS_POPUP, -3000, 100, 400, 300, none, none, none, std::ptr::null());
            let part = |class: &str, words: &str, style: u32, y: i32| CreateWindowExW(0, wide(class).as_ptr(), wide(words).as_ptr(), WS_CHILD | WS_VISIBLE | style, 120, y, 200, 26, w, none, none, std::ptr::null()) as usize;
            // Windows takes the words before a field for its name.
            let label = |words: &str, y: i32| CreateWindowExW(0, wide("STATIC").as_ptr(), wide(words).as_ptr(), WS_CHILD | WS_VISIBLE, 10, y, 100, 26, w, none, none, std::ptr::null());
            label("Customer", 20); let a = part("EDIT", "", 0, 20);
            label("Login", 60); let b = part("EDIT", "", ES_PASSWORD as u32, 60);
            let (c, d) = (part("BUTTON", "Express", BS_AUTOCHECKBOX as u32, 100), part("BUTTON", "Order", 0, 140));
            ShowWindow(w, SW_SHOWNOACTIVATE);
            tell.send((w as usize, vec![a, b, c, d])).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        });
        told.recv().unwrap()
    }
    fn typed(field: usize, words: &str) { let w: Vec<u16> = words.encode_utf16().chain([0]).collect(); unsafe { SendMessageW(field as _, WM_SETTEXT, 0, w.as_ptr() as isize); } }
    const EM_SETPASSWORDCHAR: u32 = 0xCC;
    /// The recorder itself, with the fields put before it one after another, as no window of a test is ever in front.
    #[test]
    fn a_form_is_written_down_without_its_password() {
        let _turn = crate::windows_of_a_test();
        let (w, parts) = form();
        sleep(Duration::from_millis(200));
        let all = std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let notes: Arc<Mutex<Notes>> = Arc::default();
            let mut eyes = Eyes::new(notes.clone()).unwrap();
            eyes.stage = Some(w);
            let window = Window { id: w, program: "shop.exe".into(), title: "Order form".into() };
            let hold = |eyes: &mut Eyes, field: usize, words: &str| {
                let e = eyes.uia.ElementFromHandle(HWND(field as _)).unwrap();
                let kind = e.CurrentControlType().unwrap();
                let thing = eyes.thing(&e, kind);
                let guard = eyes.guard(&e, kind, &thing, w);
                eyes.held = Some(Held { e, thing, window: window.clone(), guard, document: false, cell: false, before: String::new(), now: String::new(), formula: String::new(), told: false, looked: Instant::now(), calm: None });
                typed(field, words);
                eyes.leave();
            };
            hold(&mut eyes, parts[0], "Ann Smith");
            hold(&mut eyes, parts[1], "hunter2");
            // Shown on request, it stays one for a password.
            let e = eyes.uia.ElementFromHandle(HWND(parts[0] as _)).unwrap();
            eyes.held = Some(Held { e, thing: Thing { name: "Customer".into(), ..Thing::default() }, window: window.clone(), guard: Guard::Open, document: false, cell: false, before: String::new(), now: String::new(), formula: String::new(), told: false, looked: Instant::now(), calm: None });
            SendMessageW(parts[0] as _, EM_SETPASSWORDCHAR, '*' as usize, 0);
            typed(parts[0], "letmein");
            eyes.leave();
            let words: Vec<String> = notes.lock().unwrap().deeds.iter().map(|d| d.1.words()).collect();
            words
        }).join().unwrap();
        let text = all.join("\n");
        assert!(all[0].starts_with("Put \"Ann Smith\" into the ") && all[0].contains("\"Customer\""), "{text}");
        assert!(all[1].starts_with("The user fills in"), "{text}");
        assert!(!text.contains("hunter2") && !text.contains("letmein"), "{text}");
    }
    /// For `show.py`, which shows a real program a task on a desktop that nobody sees: `WATCH_TITLE` is a part of the title of its window, and
    /// `WATCH_SCRIPT` a list such as [{"click":"File name:"},{"text":"a"},{"keys":"enter"}]. The guide goes into the folder `WATCH_OUT`.
    #[test]
    #[ignore]
    fn shows_a_real_program() {
        let get = |n: &str| std::env::var(n).unwrap();
        let script: Vec<Value> = serde_json::from_str(&get("WATCH_SCRIPT")).unwrap();
        let title = get("WATCH_TITLE").to_lowercase();
        let find = || computer::windows().into_iter().find(|w| computer::title(*w).to_lowercase().contains(&title)).expect("no such window");
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let notes: Arc<Mutex<Notes>> = Arc::default();
        let mut eyes = Eyes::new(notes.clone()).unwrap();
        let mut last = (0, 0);
        for s in script {
            let w = find();
            eyes.stage = Some(w);
            unsafe {
                if let Some(name) = s["click"].as_str() {
                    let all = crate::ask::controls(&[w]);
                    let hit = crate::ask::meant(&all, name, s["kind"].as_str().unwrap_or_default());
                    let at = all[*hit.first().unwrap_or_else(|| panic!("nothing is called {name}"))].at;
                    last = at;
                    eyes.take(Input::Down { at, right: false });
                    quiet::click(w, quiet::Way::Plain, at, "left", 1, Duration::from_millis(80), false, &|| false).unwrap();
                    eyes.take(Input::Up { at });
                } else if let Some(t) = s["text"].as_str() {
                    eyes.follow_focus();
                    quiet::text(quiet::focus(w).unwrap_or_else(|| quiet::typing(w, Some(last))), t, Duration::from_millis(15), &|| false).unwrap();
                } else if let Some(k) = s["keys"].as_str() {
                    let keys: Vec<String> = k.split('+').map(String::from).collect();
                    // Others, such as Tab, are not looked at.
                    if k.contains('+') || PLAIN.iter().any(|p| p.1 == k) { eyes.take(Input::Keys(k.into())); }
                    quiet::press(quiet::focus(w).unwrap_or(w), &keys, Duration::from_millis(80), &|| false).unwrap();
                }
                let began = Instant::now();
                while began.elapsed() < Duration::from_millis(700) { eyes.follow_focus(); sleep(Duration::from_millis(15)); }
            }
        }
        unsafe { eyes.leave(); }
        let (name, text) = lessons::keep(std::path::Path::new(&get("WATCH_OUT")), "Shown task", "today", &notes.lock().unwrap()).unwrap();
        println!("{name}\n{text}");
    }
}
