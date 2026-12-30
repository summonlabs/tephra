//! Asks a program what is at a point of its window, the way screen readers do. It needs no mouse, so it also works in a window
//! behind others. Programs that draw everything themselves, such as most games, do not answer.
use std::{sync::mpsc, time::{Duration, Instant}};
use windows::Win32::{Foundation::{HWND, RECT}, System::{Com::*, Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_I4}}, UI::Accessibility::*};

/// A program that is busy may take for ever.
const LONGEST: Duration = Duration::from_millis(2500);

/// Asks beside the work, which goes on if the program never answers.
fn aside<T: Send + 'static>(f: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _ = tell.send(f());
    });
    told.recv_timeout(LONGEST).ok().flatten()
}

/// What the text field at a point holds. Nothing for a password, or if the program does not say.
pub fn holds(window: usize, x: i32, y: i32) -> Option<String> {
    aside(move || unsafe { sure(window, x, y)?.1.CurrentValue().ok().map(|v| v.to_string()) })
}
/// Puts text into the field at a point in place of what is there. True only if the field then holds it.
pub fn fill(window: usize, x: i32, y: i32, text: &str) -> bool {
    let text = text.to_string();
    aside(move || unsafe {
        let (e, value) = sure(window, x, y)?;
        write(&e, &value, &text).ok()?;
        // Some take it a moment later.
        for _ in 0..10 {
            if value.CurrentValue().ok()?.to_string() == text { return Some(true); }
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(false)
    }).unwrap_or(false)
}
/// The field at a point. A window that has only just opened may answer with an error at first, which does not mean that there is none.
unsafe fn sure(window: usize, x: i32, y: i32) -> Option<(IUIAutomationElement, IUIAutomationValuePattern)> {
    for _ in 0..4 {
        match field(window, x, y) {
            Ok(found) => return found,
            Err(_) => std::thread::sleep(Duration::from_millis(60)),
        }
    }
    None
}
/// The field at a point that can be written in, or the one that what is there belongs to.
unsafe fn field(window: usize, x: i32, y: i32) -> windows::core::Result<Option<(IUIAutomationElement, IUIAutomationValuePattern)>> {
    let Some((uia, wants, mut e)) = find(window, x, y)? else { return Ok(None) };
    let walk = uia.RawViewWalker()?;
    for _ in 0..4 {
        let kind = e.CachedControlType()?;
        if [UIA_EditControlTypeId, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId].contains(&kind) {
            if e.CurrentIsPassword()?.as_bool() || !e.CurrentIsEnabled()?.as_bool() { return Ok(None); }
            if let Ok(value) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                if !value.CurrentIsReadOnly()?.as_bool() { return Ok(Some((e, value))); }
            }
        }
        let Ok(up) = walk.GetParentElementBuildCache(&e, &wants) else { break };
        e = up;
    }
    Ok(None)
}

/// Lets a browser get its page ready for questions, so that the first one is not waited for. Goes on by itself.
pub fn wake(window: usize, x: i32, y: i32) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _ = unsafe { find(window, x, y) };
    });
}
/// What is there, in words, or nothing if the program does not say.
pub fn at(window: usize, x: i32, y: i32) -> Option<String> {
    aside(move || {
        let ask = || unsafe { look(window, x, y) }.ok().flatten();
        // Edge and Chrome get their page ready only once somebody asks, and answer with a bare kind until then.
        match ask() {
            Some(a) if a.contains('"') => Some(a),
            Some(_) => (0..10).find_map(|_| { std::thread::sleep(Duration::from_millis(40)); ask().filter(|a| a.contains('"')) }),
            None => None,
        }
    })
}

/// The smallest thing at a point.
unsafe fn find(window: usize, x: i32, y: i32) -> windows::core::Result<Option<(IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement)>> {
    let began = Instant::now();
    let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    let wants = uia.CreateCacheRequest()?;
    for p in [UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UIA_NamePropertyId, UIA_LocalizedControlTypePropertyId, UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId, UIA_HelpTextPropertyId,
        UIA_FullDescriptionPropertyId, UIA_LegacyIAccessibleDescriptionPropertyId, UIA_ValueValuePropertyId, UIA_RangeValueValuePropertyId, UIA_ToggleToggleStatePropertyId, UIA_IsTogglePatternAvailablePropertyId] { wants.AddProperty(p)?; }
    wants.SetTreeFilter(&uia.RawViewCondition()?)?;
    let all = uia.CreateTrueCondition()?;
    let mut open = vec![uia.ElementFromHandleBuildCache(HWND(window as _), &wants)?];
    let mut best: Option<(i64, IUIAutomationElement)> = None;
    while let Some(e) = open.pop() {
        if began.elapsed() > LONGEST * 2 / 5 { break; }
        let Ok(inner) = e.FindAllBuildCache(TreeScope_Children, &all, &wants) else { continue };
        for n in 0..inner.Length()? {
            let c = inner.GetElement(n)?;
            let r: RECT = c.CachedBoundingRectangle()?;
            let (wide, high) = ((r.right - r.left) as i64, (r.bottom - r.top) as i64);
            let has = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
            // Something without a size may still hold things that have one.
            if !has && wide * high > 0 { continue; }
            if has && !c.CachedIsOffscreen()?.as_bool() && best.as_ref().is_none_or(|(small, _)| wide * high <= *small) { best = Some((wide * high, c.clone())); }
            open.push(c);
        }
    }
    Ok(best.map(|(_, e)| (uia, wants, e)))
}

unsafe fn look(window: usize, x: i32, y: i32) -> windows::core::Result<Option<String>> {
    let Some((uia, wants, e)) = find(window, x, y)? else { return Ok(None) };
    // Text and pictures inside a button belong to it.
    let walk = uia.RawViewWalker()?;
    let mut e = e;
    for _ in 0..3 {
        let kind = e.CachedControlType()?;
        if ![UIA_TextControlTypeId, UIA_ImageControlTypeId, UIA_GroupControlTypeId].contains(&kind) || !describe(&e)?.1 { if ![UIA_TextControlTypeId, UIA_ImageControlTypeId].contains(&kind) { break; } }
        let Ok(up) = walk.GetParentElementBuildCache(&e, &wants) else { break };
        if ![UIA_ButtonControlTypeId, UIA_HyperlinkControlTypeId, UIA_MenuItemControlTypeId, UIA_TabItemControlTypeId, UIA_ListItemControlTypeId, UIA_CheckBoxControlTypeId].contains(&up.CachedControlType()?) { break; }
        e = up;
    }
    Ok(Some(describe(&e)?.0))
}

/// Its kind, name, description, value and whether it can be used, as far as they are known. And whether that is more than a kind.
unsafe fn describe(e: &IUIAutomationElement) -> windows::core::Result<(String, bool)> {
    let text = |p| e.GetCachedPropertyValue(p).ok().and_then(|v| words(&v)).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
    let short = |s: String| if s.chars().count() > 300 { s.chars().take(300).chain("...".chars()).collect() } else { s };
    let mut said: Vec<String> = vec![];
    let mut out = text(UIA_LocalizedControlTypePropertyId).unwrap_or_default();
    if let Some(name) = text(UIA_NamePropertyId) { out += &format!(" \"{}\"", short(name.clone())); said.push(name); }
    for p in [UIA_FullDescriptionPropertyId, UIA_HelpTextPropertyId, UIA_LegacyIAccessibleDescriptionPropertyId] {
        if let Some(more) = text(p).filter(|m| !said.contains(m)) { out += &format!(", described as \"{}\"", short(more.clone())); said.push(more); }
    }
    if let Some(v) = text(UIA_ValueValuePropertyId).filter(|v| !said.contains(v)) { out += &format!(", value \"{}\"", short(v)); }
    if !e.CachedIsEnabled()?.as_bool() { out += ", switched off"; }
    Ok((out, !said.is_empty()))
}
unsafe fn words(v: &VARIANT) -> Option<String> { let v = &v.Anonymous.Anonymous; (v.vt == VT_BSTR).then(|| v.Anonymous.bstrVal.to_string()) }

/// Something in a window that has a name or can be used: what it is, where its middle is, and how it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Control { pub kind: String, pub name: String, pub at: (i32, i32), pub size: (i32, i32), pub value: Option<String>, pub off: bool, pub on: bool }
/// How it can be used without a mouse, as the program offers it.
#[derive(Clone, Copy, Default)]
struct Ways { press: bool, toggle: bool, select: bool, open: bool, write: bool, slide: bool }
impl Ways { fn any(self) -> bool { self.press || self.toggle || self.select || self.open || self.write || self.slide } }
/// A page can have thousands. More than this is no overview any more.
const LISTED: usize = 400;

unsafe fn yes(e: &IUIAutomationElement, p: UIA_PROPERTY_ID) -> bool { e.GetCachedPropertyValue(p).is_ok_and(|v| { let v = &v.Anonymous.Anonymous; v.vt == VT_BOOL && v.Anonymous.boolVal.0 != 0 }) }
unsafe fn number(e: &IUIAutomationElement, p: UIA_PROPERTY_ID) -> Option<i32> { let v = e.GetCachedPropertyValue(p).ok()?; let v = &v.Anonymous.Anonymous; (v.vt == VT_I4).then(|| v.Anonymous.lVal) }
unsafe fn ways(e: &IUIAutomationElement) -> Ways {
    let writes = yes(e, UIA_IsValuePatternAvailablePropertyId) && !yes(e, UIA_ValueIsReadOnlyPropertyId) && !yes(e, UIA_IsPasswordPropertyId);
    Ways { press: yes(e, UIA_IsInvokePatternAvailablePropertyId), toggle: yes(e, UIA_IsTogglePatternAvailablePropertyId), select: yes(e, UIA_IsSelectionItemPatternAvailablePropertyId),
        open: yes(e, UIA_IsExpandCollapsePatternAvailablePropertyId), write: writes, slide: yes(e, UIA_IsRangeValuePatternAvailablePropertyId) }
}
const NEEDED: [UIA_PROPERTY_ID; 21] = [UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UIA_NamePropertyId, UIA_LocalizedControlTypePropertyId, UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId,
    UIA_HelpTextPropertyId, UIA_ValueValuePropertyId, UIA_ToggleToggleStatePropertyId, UIA_IsTogglePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId, UIA_ValueIsReadOnlyPropertyId, UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsPasswordPropertyId, UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_RangeValueValuePropertyId, UIA_ProcessIdPropertyId];
/// Everything in these windows that can be used or read as a field, in reading order.
unsafe fn gather(windows: &[usize]) -> windows::core::Result<Vec<(Control, IUIAutomationElement, Ways)>> {
    let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    // Otherwise Windows brings the program to the front before each use, or tries for two seconds.
    if let Ok(two) = windows_core::Interface::cast::<IUIAutomation2>(&uia) { let _ = two.SetAutoSetFocus(false); }
    let wants = uia.CreateCacheRequest()?;
    for p in NEEDED { wants.AddProperty(p)?; }
    let any = uia.ControlViewCondition()?;
    let mut all: Vec<(Control, IUIAutomationElement, Ways)> = vec![];
    for w in windows {
        let Ok(root) = uia.ElementFromHandle(HWND(*w as _)) else { continue };
        let Ok(found) = root.FindAllBuildCache(TreeScope_Descendants, &any, &wants) else { continue };
        for n in 0..found.Length()? {
            let e = found.GetElement(n)?;
            let (r, how): (RECT, Ways) = (e.CachedBoundingRectangle()?, ways(&e));
            if !how.any() || r.right - r.left < 3 || r.bottom - r.top < 3 || e.CachedIsOffscreen()?.as_bool() { continue; }
            let text = |p| e.GetCachedPropertyValue(p).ok().and_then(|v| words(&v)).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
            let name = text(UIA_NamePropertyId).or_else(|| text(UIA_HelpTextPropertyId)).unwrap_or_default();
            // One without a name is only of use as a field.
            if name.is_empty() && !how.write && !how.slide { continue; }
            let value = if yes(&e, UIA_IsPasswordPropertyId) { None } else { text(UIA_ValueValuePropertyId) }.filter(|v| *v != name);
            let c = Control { kind: text(UIA_LocalizedControlTypePropertyId).unwrap_or_default(), name, at: ((r.left + r.right) / 2, (r.top + r.bottom) / 2), size: (r.right - r.left, r.bottom - r.top), value,
                off: !e.CachedIsEnabled()?.as_bool(), on: number(&e, UIA_ToggleToggleStatePropertyId) == Some(1) && how.toggle || how.select && yes(&e, UIA_SelectionItemIsSelectedPropertyId) };
            // A window that lies over another is found in both, and a group around a single thing repeats it.
            if all.iter().any(|(l, ..)| l.at == c.at && l.name == c.name && l.kind == c.kind) { continue; }
            all.push((c, e, how));
            if all.len() >= LISTED { return Ok(all); }
        }
    }
    Ok(all)
}
/// What can be used in these windows. Empty if the programs do not say, such as games.
pub fn controls(windows: &[usize]) -> Vec<Control> {
    let list = windows.to_vec();
    aside(move || {
        let ask = || unsafe { gather(&list) }.ok().map(|l| l.into_iter().map(|(c, ..)| c).collect::<Vec<_>>()).unwrap_or_default();
        let mut got = ask();
        // A browser shows only its own buttons until its page is ready.
        for _ in 0..4 { if got.len() > 30 { break; } std::thread::sleep(Duration::from_millis(60)); let more = ask(); if more.len() == got.len() { break; } got = more; }
        Some(got)
    }).unwrap_or_default()
}
fn plain(s: &str) -> String { s.to_lowercase().replace(['&', '\u{2026}'], "").trim().trim_end_matches([':', '.']).trim().to_string() }
/// Which of them is meant: the exact name before one that begins so, and that before one that has it somewhere. All that fit equally well.
pub fn meant(list: &[Control], name: &str, kind: &str) -> Vec<usize> {
    let (want, sort) = (plain(name), plain(kind));
    let fits = |c: &Control| sort.is_empty() || plain(&c.kind).contains(&sort) || sort.contains(&plain(&c.kind));
    let tiers: [&dyn Fn(&str) -> bool; 3] = [&|n| n == want, &|n| n.starts_with(&want), &|n| n.contains(&want)];
    for of_kind in [true, false] { for t in &tiers {
        let hit: Vec<usize> = (0..list.len()).filter(|n| (!of_kind || fits(&list[*n])) && t(&plain(&list[*n].name))).collect();
        if !hit.is_empty() { return hit; }
    } }
    vec![]
}
/// What came of using something.
#[derive(Debug, PartialEq)]
pub enum Used { Done, Holds(String), /** It has not answered yet, as when it opens a window that waits for the user. */ Busy, No(String) }

/// Puts text into a field in place of what is there. A field of Windows itself gets it as if somebody had typed over it: set from outside
/// it shows the new text, but the window for saving is not told and goes on with the old name.
unsafe fn write(e: &IUIAutomationElement, v: &IUIAutomationValuePattern, text: &str) -> windows::core::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG};
    const EM_SETSEL: u32 = 0xB1;
    const EM_REPLACESEL: u32 = 0xC2;
    let own = e.CurrentNativeWindowHandle().map(|h| h.0 as usize).unwrap_or(0);
    if own != 0 && crate::quiet::class(own).eq_ignore_ascii_case("edit") {
        let (wide, mut r): (Vec<u16>, usize) = (text.encode_utf16().chain([0]).collect(), 0);
        let tell = |m: u32, w: usize, l: isize, r: &mut usize| SendMessageTimeoutW(own as _, m, w, l, SMTO_ABORTIFHUNG, 1000, r) != 0;
        if tell(EM_SETSEL, 0, -1, &mut r) && tell(EM_REPLACESEL, 1, wide.as_ptr() as isize, &mut r) && v.CurrentValue()?.to_string() == text { return Ok(()); }
    }
    v.SetValue(&windows_core::BSTR::from(text))
}
unsafe fn put(e: &IUIAutomationElement, how: Ways, value: &str) -> windows::core::Result<Used> {
    if how.write {
        let v = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?;
        write(e, &v, value)?;
        for _ in 0..8 { if v.CurrentValue()?.to_string() == value { break; } std::thread::sleep(Duration::from_millis(20)); }
        return Ok(Used::Holds(v.CurrentValue()?.to_string()));
    }
    if how.slide {
        let v = e.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)?;
        let Ok(n) = value.trim().trim_end_matches('%').trim().parse::<f64>() else { return Ok(Used::No("It takes a number.".into())) };
        let (least, most) = (v.CurrentMinimum()?, v.CurrentMaximum()?);
        if n < least || n > most { return Ok(Used::No(format!("It goes from {least} to {most}."))); }
        v.SetValue(n)?;
        return Ok(Used::Holds(v.CurrentValue()?.to_string()));
    }
    Ok(Used::No("Nothing can be written there. If it is a list, use it first, which opens it.".into()))
}
unsafe fn push(e: &IUIAutomationElement, how: Ways) -> windows::core::Result<Used> {
    if how.press { e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke()?; }
    else if how.toggle { e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?.Toggle()?; }
    else if how.select { e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?.Select()?; }
    else if how.open {
        let p = e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)?;
        if p.CurrentExpandCollapseState()? == ExpandCollapseState_Expanded { p.Collapse()?; } else { p.Expand()?; }
    } else { return Ok(Used::No("It is a field: give a value.".into())); }
    Ok(Used::Done)
}
/// Uses the thing that is the same as `c`: presses it, or puts a value into it. It needs no mouse, and the window may be behind others.
pub fn work(windows: &[usize], c: &Control, value: Option<&str>) -> Used {
    let (list, c, value) = (windows.to_vec(), c.clone(), value.map(String::from));
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let done = (|| unsafe {
            let all = gather(&list).ok()?;
            let (now, e, how) = all.into_iter().filter(|(n, ..)| n.name == c.name && n.kind == c.kind).min_by_key(|(n, ..)| (n.at.0 - c.at.0).abs() + (n.at.1 - c.at.1).abs())?;
            if now.off { return Some(Used::No("It is switched off.".into())); }
            Some(match &value { Some(v) => put(&e, how, v), None => push(&e, how) }.unwrap_or_else(|e| Used::No(format!("The program refused: {}.", e.message()))))
        })();
        let _ = tell.send(done.unwrap_or(Used::No("It is not there any more.".into())));
    });
    told.recv_timeout(Duration::from_millis(1800)).unwrap_or(Used::Busy)
}
/// Presses what is at a point, for a program that takes no clicks from outside. False for a canvas, a field, or if there is nothing to press.
pub fn press_at(windows: &[usize], x: i32, y: i32) -> bool {
    let inside = |c: &Control| (c.at.0 - x).abs() * 2 <= c.size.0 && (c.at.1 - y).abs() * 2 <= c.size.1;
    let Some(c) = controls(windows).into_iter().filter(inside).min_by_key(|c| c.size.0 as i64 * c.size.1 as i64) else { return false };
    !c.off && matches!(work(windows, &c, None), Used::Done | Used::Busy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn the_nearest_name_is_meant() {
        let c = |kind: &str, name: &str| Control { kind: kind.into(), name: name.into(), at: (0, 0), size: (9, 9), value: None, off: false, on: false };
        let l = [c("button", "Save"), c("button", "Save as\u{2026}"), c("edit", "File name:"), c("combo box", "File name:"), c("list item", "Dark red"), c("list item", "Red"), c("menu item", "&File")];
        assert_eq!(meant(&l, "save", ""), [0], "the exact one before one that begins so");
        assert_eq!(meant(&l, "Save as...", ""), [1]);
        assert_eq!((meant(&l, "red", ""), meant(&l, "dark", "")), (vec![5], vec![4]));
        assert_eq!((meant(&l, "File name", "edit"), meant(&l, "file name:", "")), (vec![2], vec![2, 3]));
        assert_eq!((meant(&l, "File", ""), meant(&l, "nothing", "")), (vec![6], vec![]));
        assert_eq!(meant(&l, "Red", "button"), [5], "a wrong kind is no reason to find nothing");
    }
    /// A window with a text field of Windows itself. It is far from every screen and never comes to the front.
    fn window(password: bool) -> (usize, usize) {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let (none, edit) = (std::ptr::null_mut(), wide("EDIT"));
            let w = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, wide("STATIC").as_ptr(), wide("fields").as_ptr(), WS_POPUP, -3000, 100, 400, 300, none, none, none, std::ptr::null());
            let e = CreateWindowExW(0, edit.as_ptr(), wide("old words").as_ptr(), WS_CHILD | WS_VISIBLE | if password { ES_PASSWORD as u32 } else { 0 }, 50, 50, 300, 30, w, none, none, std::ptr::null());
            ShowWindow(w, SW_SHOWNOACTIVATE);
            tell.send((w as usize, e as usize)).unwrap();
            let mut m = std::mem::zeroed();
            while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        });
        told.recv().unwrap()
    }

    #[test]
    fn a_field_is_filled_and_tells_what_it_holds() {
        let _turn = crate::windows_of_a_test();
        let (w, e) = window(false);
        let at = (-2900, 165);
        assert_eq!(holds(w, at.0, at.1).as_deref(), Some("old words"));
        assert!(fill(w, at.0, at.1, "Anthropic"));
        assert_eq!(holds(w, at.0, at.1).as_deref(), Some("Anthropic"));
        // The same by messages alone, for a program that does not answer.
        crate::quiet::empty(e).unwrap();
        crate::quiet::text(e, "Köln 2", Duration::from_millis(5)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(holds(w, at.0, at.1).as_deref(), Some("Köln 2"));
        assert_eq!(holds(w, -2990, 390), None, "there is no field");
        assert!(!fill(w, -2990, 390, "x"));
    }
    #[test]
    fn a_password_stays_unread() {
        let _turn = crate::windows_of_a_test();
        let (w, _) = window(true);
        assert_eq!(holds(w, -2900, 165), None);
    }
}
