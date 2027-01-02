//! Asks a program what is at a point of its window, the way screen readers do. It needs no mouse, so it also works in a window
//! behind others. Programs that draw everything themselves, such as most games, do not answer.
use std::{sync::mpsc, time::{Duration, Instant}};
use windows::Win32::{Foundation::{HWND, RECT}, System::{Com::*, Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_I4}}, UI::Accessibility::*};

/// A program that is busy may take for ever.
const LONGEST: Duration = Duration::from_millis(2500);

/// Asks beside the work, which goes on if the program never answers.
pub fn aside<T: Send + 'static>(f: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _ = tell.send(f());
    });
    told.recv_timeout(LONGEST).ok().flatten()
}

/// What stands in the line above the sheet of Excel, which shows the cell that is written in. None if it does not say.
pub fn formula(window: usize) -> Option<String> {
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let named = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("FormulaBar")).ok()?;
        let e = uia.ElementFromHandle(HWND(window as _)).ok()?.FindFirst(TreeScope_Descendants, &named).ok()?;
        Some(e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?.DocumentRange().ok()?.GetText(200).ok()?.to_string().trim().to_string())
    })
}
/// What `replace` may take the place of, where the cursor is.
#[derive(Debug, PartialEq)]
pub enum Instead {
    /// All that is in the field, which lies at this point.
    Field((i32, i32)),
    /// Only what is selected: typing over it does that.
    Selected,
    /// It is a document with nothing selected, so all of it would be gone.
    Nothing,
    Unknown,
}
/// Finds the field or the document with the cursor. `at` is where the cursor was put last, if that is known; `real` says that the keys come
/// from the user's keyboard, which go to the one place that has the focus of the whole PC.
pub fn instead(windows: &[usize], at: Option<(i32, i32)>, real: bool) -> Instead {
    const WRITTEN_IN: [UIA_CONTROLTYPE_ID; 4] = [UIA_EditControlTypeId, UIA_ComboBoxControlTypeId, UIA_SpinnerControlTypeId, UIA_DocumentControlTypeId];
    let list = windows.to_vec();
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let walk = uia.RawViewWalker().ok()?;
        let up_to_field = |mut e: IUIAutomationElement, web: bool| { for _ in 0..4 {
            let kind = e.CurrentControlType().ok()?;
            // A page in a browser is a document as well, but its fields count by themselves.
            if WRITTEN_IN.contains(&kind) { return if web && kind == UIA_DocumentControlTypeId { None } else { Some(e) }; }
            e = walk.GetParentElement(&e).ok()?;
        } None };
        let is_web = |w: usize| { let c = crate::quiet::class(w).to_lowercase(); c.contains("chrome") || c.contains("mozilla") };
        // The place that was clicked counts first, in whichever of the windows it is.
        let clicked = at.and_then(|(x, y)| list.iter().find_map(|w| find(*w, x, y).ok().flatten().and_then(|f| up_to_field(f.2, is_web(*w)))));
        let (has, document) = (uia.CreatePropertyCondition(UIA_HasKeyboardFocusPropertyId, &VARIANT::from(true)).ok()?, uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_DocumentControlTypeId.0)).ok()?);
        for w in list {
            let web = is_web(w);
            let root = uia.ElementFromHandle(HWND(w as _)).ok();
            let program = root.as_ref().and_then(|r| r.CurrentProcessId().ok());
            // The user may stand in a field of another program meanwhile. Only one of this program is meant.
            let focus = || if real { uia.GetFocusedElement().ok().filter(|e| e.CurrentProcessId().ok() == program) } else { root.as_ref()?.FindFirst(TreeScope_Descendants, &has).ok() }
                .or_else(|| crate::quiet::focus(w).filter(|_| !web).and_then(|f| uia.ElementFromHandle(HWND(f as _)).ok())).and_then(|e| up_to_field(e, web));
            let found = clicked.clone().or_else(focus)
                // A browser gets its page ready only once somebody asks.
                .or_else(|| if web { (0..8).find_map(|_| { std::thread::sleep(Duration::from_millis(40)); focus() }) } else { None })
                .or_else(|| if web { None } else { root.as_ref()?.FindFirst(TreeScope_Descendants, &document).ok() });
            let Some(e) = found else { continue };
            let is_document = e.CurrentControlType().ok()? == UIA_DocumentControlTypeId;
            let r = e.CurrentBoundingRectangle().ok()?;
            let here = Instead::Field(((r.left + r.right) / 2, (r.top + r.bottom) / 2));
            let Ok(text) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) else { if is_document { return Some(Instead::Nothing); } return Some(here); };
            let all = text.DocumentRange().ok()?.GetText(4000).ok()?.to_string();
            let mut chosen = 0;
            if let Ok(ranges) = text.GetSelection() { for i in 0..ranges.Length().ok()? { chosen += ranges.GetElement(i).ok()?.GetText(4000).ok()?.to_string().chars().count(); } }
            let lines = all.trim().contains(['\r', '\n', '\u{b}']);
            return Some(if chosen > 0 && (is_document || lines) { Instead::Selected } else if is_document && !all.trim().is_empty() { Instead::Nothing } else { here });
        }
        None
    }).unwrap_or(Instead::Unknown)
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
    // The general way goes through all the cells of Excel until its time is up, twice for each click.
    if let Some((c, _)) = excel(window, x, y, (1, 1)).filter(|(c, _)| !c.name.is_empty()) { return Some(format!("item \"{}\"{}", c.name, if c.holds.is_empty() { String::new() } else { format!(", value \"{}\"", c.holds.chars().take(300).collect::<String>()) })); }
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

/// Adds an item of a list to what is selected, or takes it out again, as a click with Ctrl does. It needs no key and no mouse. Says what is
/// selected then, or nothing if there is no such item.
pub fn join(window: usize, x: i32, y: i32) -> Option<String> {
    aside(move || unsafe {
        let (uia, _, mut e) = find(window, x, y).ok()??;
        let walk = uia.RawViewWalker().ok()?;
        for _ in 0..6 {
            if e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).is_ok() { return added(&e).ok(); }
            e = walk.GetParentElement(&e).ok()?;
        }
        None
    })
}
/// How many files are selected in a window of File Explorer or on the desktop. None if it does not say.
pub fn chosen(window: usize) -> Option<usize> {
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let count = |e: &IUIAutomationElement| e.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId).and_then(|s| s.GetCurrentSelection()?.Length()).ok();
        // The list with the files has the cursor, or one of its files has.
        if let Ok(e) = uia.GetFocusedElement() {
            if let Some(n) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).ok().and_then(|p| p.CurrentSelectionContainer().ok()).and_then(|c| count(&c)) { return Some(n as usize); }
        }
        let list = uia.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("UIItemsView")).ok()?;
        let root = uia.ElementFromHandle(HWND(window as _)).ok()?;
        count(&root.FindFirst(TreeScope_Descendants, &list).ok()?).map(|n| n as usize)
    })
}
unsafe fn added(e: &IUIAutomationElement) -> windows::core::Result<String> {
    let p = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)?;
    let was = p.CurrentIsSelected()?.as_bool();
    if was { p.RemoveFromSelection()?; } else { p.AddToSelection()?; }
    std::thread::sleep(Duration::from_millis(60));
    let mut all = vec![];
    if let Ok(list) = p.CurrentSelectionContainer().and_then(|c| c.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)).and_then(|s| s.GetCurrentSelection()) {
        for n in 0..list.Length()? { all.push(format!("\"{}\"", list.GetElement(n)?.CurrentName()?)); }
    }
    let (many, rest) = (all.len(), if all.len() > 12 { " and more" } else { "" });
    Ok(format!("\"{}\" was {}. Selected now: {many}{}{}{rest}. ", e.CurrentName()?, if was { "taken out of the selection" } else { "added to the selection" }, if many > 0 { ", " } else { "" }, all.into_iter().take(12).collect::<Vec<_>>().join(", ")))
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
    if dormant(&e) { return Ok(Some(format!("edit \"{}\". {DORMANT}", e.CachedName()?))); }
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
    for w in windows.iter().flat_map(|w| crate::quiet::parts(*w)) {
        let Ok(root) = uia.ElementFromHandle(HWND(w as _)) else { continue };
        let Ok(found) = root.FindAllBuildCache(TreeScope_Descendants, &any, &wants) else { continue };
        for n in 0..found.Length()? {
            let e = found.GetElement(n)?;
            let (r, mut how): (RECT, Ways) = (e.CachedBoundingRectangle()?, ways(&e));
            if !how.any() && dormant(&e) { how.write = true; }
            // Pages often draw a switch themselves and keep the real one beside it, a pixel large. It is the one that can be used by name.
            let drawn = how.toggle && r.right > r.left && r.bottom > r.top;
            if !how.any() || !drawn && (r.right - r.left < 3 || r.bottom - r.top < 3) || e.CachedIsOffscreen()?.as_bool() { continue; }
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
/// What is around a point of these windows, and all that stands in the rows there, as wide as the window.
pub fn around(windows: &[usize], y: i32, reach: i32) -> Vec<crate::aimed::Thing> {
    let list = windows.to_vec();
    aside(move || {
        let ask = || unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            if let Ok(two) = windows_core::Interface::cast::<IUIAutomation2>(&uia) { let _ = two.SetAutoSetFocus(false); }
            let wants = uia.CreateCacheRequest().ok()?;
            for p in NEEDED { wants.AddProperty(p).ok()?; }
            let any = uia.ControlViewCondition().ok()?;
            let (mut out, mut all): (Vec<crate::aimed::Thing>, usize) = (vec![], 0);
            for w in list.iter().flat_map(|w| crate::quiet::parts(*w)) {
                let Ok(found) = uia.ElementFromHandle(HWND(w as _)).and_then(|root| root.FindAllBuildCache(TreeScope_Descendants, &any, &wants)) else { continue };
                for n in 0..found.Length().unwrap_or(0) {
                    let Ok(e) = found.GetElement(n) else { continue };
                    all += 1;
                    let Ok(r) = e.CachedBoundingRectangle() else { continue };
                    if r.right - r.left < 3 || r.bottom - r.top < 3 || r.top > y + reach || r.bottom < y - reach || e.CachedIsOffscreen().is_ok_and(|o| o.as_bool()) { continue; }
                    let text = |p| e.GetCachedPropertyValue(p).ok().and_then(|v| words(&v)).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
                    let (named, kind) = (text(UIA_NamePropertyId).or_else(|| text(UIA_HelpTextPropertyId)), e.CachedControlType().unwrap_or_default());
                    // What has no name can still be told by its neighbour.
                    if named.is_none() && !ways(&e).any() { continue; }
                    let name = named.unwrap_or_default();
                    // A page, a group or a list is where things are, and no thing to click.
                    let holder = [UIA_DocumentControlTypeId, UIA_PaneControlTypeId, UIA_GroupControlTypeId, UIA_WindowControlTypeId, UIA_ListControlTypeId, UIA_TableControlTypeId, UIA_DataGridControlTypeId, UIA_TreeControlTypeId, UIA_ToolBarControlTypeId, UIA_MenuBarControlTypeId, UIA_TabControlTypeId, UIA_TitleBarControlTypeId].contains(&kind)
                        // Pages make links of such groups.
                        && !(kind == UIA_GroupControlTypeId && ways(&e).press);
                    out.push(crate::aimed::Thing { name, kind: text(UIA_LocalizedControlTypePropertyId).unwrap_or_default(), at: [r.left, r.top, r.right, r.bottom], usable: !holder && ways(&e).any(), off: !e.CachedIsEnabled().is_ok_and(|o| o.as_bool()) });
                }
            }
            Some((out, all))
        };
        let mut got = ask()?;
        // A browser shows only its own buttons until its page is ready.
        for _ in 0..4 { if got.1 > 60 { break; } std::thread::sleep(Duration::from_millis(60)); let more = ask()?; if more.1 == got.1 { break; } got = more; }
        Some(got.0)
    }).unwrap_or_default()
}
/// Puts the text cursor into what is at a point. Keys after a field was filled by its name would otherwise go where the cursor was before.
pub fn focus(window: usize, x: i32, y: i32) -> bool { aside(move || unsafe { sure(window, x, y)?.0.SetFocus().ok().map(|_| true) }).unwrap_or(false) }
/// The switch or check box nearest to a point, and whether it is on now, so that a click on it can be told apart from one beside it.
pub fn switched(windows: &[usize], at: (i32, i32)) -> Option<(String, bool)> {
    let list = windows.to_vec();
    let all = aside(move || Some(unsafe { gather(&list) }.ok()?.into_iter().filter(|(c, _, how)| how.toggle && !c.name.is_empty()).map(|(c, ..)| c).collect::<Vec<_>>()))?;
    nearest(&all, at).map(|c| (c.name.clone(), c.on))
}
/// In the same row, and no further than a switch is from what is drawn for it.
fn nearest(all: &[Control], at: (i32, i32)) -> Option<&Control> {
    let far = |c: &Control| (((c.at.0 - at.0).abs() - c.size.0 / 2).max(0), ((c.at.1 - at.1).abs() - c.size.1 / 2).max(0));
    all.iter().filter(|c| { let (x, y) = far(c); x <= 90 && y <= 24 }).min_by_key(|c| { let (x, y) = far(c); x + y * 4 })
}
/// What a click at a point of a page would really reach: its name and those of what it is in, the inner one first. The page itself answers,
/// so a message that lies over a button is known, also in a window behind others. None if it does not tell.
pub fn reached(window: usize, x: i32, y: i32) -> Option<Vec<String>> {
    use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
    use windows_core::Interface;
    const CLIENT: u32 = -4i32 as u32;
    aside(move || unsafe {
        let itself = VARIANT::from(0i32);
        let ask = || -> Option<Vec<String>> {
            let mut found = std::ptr::null_mut();
            AccessibleObjectFromWindow(HWND(window as _), CLIENT, &IAccessible::IID, &mut found).ok()?;
            let page = IAccessible::from_raw(found);
            let mut at = page.clone();
            for _ in 0..8 {
                let Ok(hit) = at.accHitTest(x, y) else { break };
                let v = &hit.Anonymous.Anonymous;
                if v.vt != windows::Win32::System::Variant::VT_DISPATCH { break; }
                let Some(inner) = v.Anonymous.pdispVal.as_ref().and_then(|d| d.cast::<IAccessible>().ok()) else { break };
                if inner == at { break; }
                at = inner;
            }
            if at == page { return None; }
            let mut names = vec![];
            for _ in 0..4 {
                names.push(at.get_accName(&itself).map(|n| n.to_string()).unwrap_or_default());
                let Some(up) = at.accParent().ok().and_then(|d| d.cast::<IAccessible>().ok()).filter(|u| *u != page) else { break };
                at = up;
            }
            Some(names)
        };
        // The first answer may still be the one of a moment ago: the page looks it up while it answers.
        ask()?;
        std::thread::sleep(Duration::from_millis(40));
        ask()
    })
}
/// A cell of a sheet: its address, what it holds, and where it lies: left, top, right, low.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell { pub name: String, pub holds: String, pub at: [i32; 4] }
impl Cell { pub fn has(&self, x: i32, y: i32) -> bool { let [l, t, r, b] = self.at; x >= l && x < r && y >= t && y < b } }
/// The cell of LibreOffice Calc at a point, and the one with this address (column, row) if it is not that one but can be seen. Its table
/// offers UI Automation no cells, but the older way to ask what is at a point names them, within about 20 ms.
pub fn calc(window: usize, x: i32, y: i32, meant: (u32, u32)) -> Option<(Cell, Option<Cell>)> {
    use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
    use windows_core::Interface;
    const CLIENT: u32 = -4i32 as u32;
    aside(move || unsafe {
        let itself = VARIANT::from(0i32);
        let mut found = std::ptr::null_mut();
        AccessibleObjectFromWindow(HWND(window as _), CLIENT, &IAccessible::IID, &mut found).ok()?;
        let all = IAccessible::from_raw(found);
        let cell = |x: i32, y: i32| -> Option<Cell> {
            let mut at = all.clone();
            for _ in 0..12 {
                let Ok(hit) = at.accHitTest(x, y) else { break };
                let v = &hit.Anonymous.Anonymous;
                if v.vt != windows::Win32::System::Variant::VT_DISPATCH { break; }
                let Some(inner) = v.Anonymous.pdispVal.as_ref().and_then(|d| d.cast::<IAccessible>().ok()) else { break };
                if inner == at { break; }
                at = inner;
            }
            let name = at.get_accName(&itself).ok()?.to_string();
            crate::cell::address(&name)?;
            let (mut l, mut t, mut w, mut h) = (0, 0, 0, 0);
            at.accLocation(&mut l, &mut t, &mut w, &mut h, &itself).ok()?;
            Some(Cell { name, holds: at.get_accValue(&itself).map(|v| v.to_string()).unwrap_or_default(), at: [l, t, l + w, t + h] })
        };
        let here = cell(x, y)?;
        // From cell to cell towards the one that is meant, as rows and columns differ in size.
        let mut near = here.clone();
        for _ in 0..10 {
            let (column, row) = crate::cell::address(&near.name)?;
            if (column, row) == meant { break; }
            let [l, t, r, b] = near.at;
            let go = |from: u32, to: u32, low: i32, high: i32| (low + high) / 2 + (to as i32 - from as i32).clamp(-200, 200) * (high - low).max(1);
            let Some(next) = cell(go(column, meant.0, l, r), go(row, meant.1, t, b)).filter(|n| n.name != near.name) else { break };
            near = next;
        }
        if crate::cell::address(&near.name) == Some(meant) { let there = (near != here).then_some(near); return Some((here, there)); }
        // Perhaps it is a part of a merged one, which goes by the name of its first cell. The cells beside that one tell how far it goes. A
        // hidden row or column is not reached either, but lies in no other cell.
        let ([l, t, r, b], (column, row)) = (here.at, crate::cell::address(&here.name)?);
        let beside = |one: (i32, i32), other: (i32, i32)| [one, other].iter().find_map(|(x, y)| crate::cell::address(&cell(*x, *y)?.name));
        let low = || meant.1 == row || beside((l - 3, b - 3), (r + 3, b - 3)).is_some_and(|c| c.1 >= meant.1);
        let far = || meant.0 == column || beside((r - 3, t - 3), (r - 3, b + 3)).is_some_and(|c| c.0 >= meant.0);
        let inside = meant.0 >= column && meant.1 >= row && low() && far();
        let there = inside.then(|| here.clone());
        Some((here, there))
    })
}
/// The same for Excel, which tells it by rows and columns within a few ms. They count from the first one that is shown, and a sheet with
/// frozen rows or columns has up to four parts that each count for themselves. Looked for by its name, a cell that is not there takes up to
/// 13 seconds.
pub fn excel(window: usize, x: i32, y: i32, meant: (u32, u32)) -> Option<(Cell, Option<Cell>)> {
    let sheet = crate::quiet::cells(window)?;
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let (any, grid) = (uia.CreateTrueCondition().ok()?, uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("Grid")).ok()?);
        let within = |e: &IUIAutomationElement| e.FindAll(TreeScope_Children, &any).and_then(|l| (0..l.Length()?).map(|n| l.GetElement(n)).collect::<windows::core::Result<Vec<_>>>()).unwrap_or_default();
        // Level by level, as a search through all would go through thousands of cells first.
        let mut level = vec![uia.ElementFromHandle(HWND(sheet as _)).ok()?];
        let mut parts = vec![];
        for _ in 0..4 {
            if let Some(e) = level.iter().find(|e| e.FindFirst(TreeScope_Children, &grid).is_ok()) { parts = within(e); break; }
            level = level.iter().flat_map(within).collect();
        }
        let has = |e: &IUIAutomationElement| e.CurrentBoundingRectangle().is_ok_and(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
        let (grids, over): (Vec<_>, Vec<_>) = parts.into_iter().partition(|e| e.CurrentAutomationId().is_ok_and(|n| n == "Grid"));
        // A chart or a picture lies over the cells, so none is hit: that one has no name.
        if over.iter().any(has) { return Some((Cell { name: String::new(), holds: String::new(), at: [0; 4] }, None)); }
        let rect = |e: &IUIAutomationElement| e.CurrentBoundingRectangle().ok().map(|r| [r.left, r.top, r.right, r.bottom]);
        let (mut here, mut there) = (None, None);
        for e in &grids {
            let Ok(g) = e.GetCurrentPatternAs::<IUIAutomationGridPattern>(UIA_GridPatternId) else { continue };
            let (rows, columns) = (g.CurrentRowCount().ok()?, g.CurrentColumnCount().ok()?);
            let cell = |r: i32, c: i32| g.GetItem(r, c).ok();
            if has(e) {
                // The first row and column that end behind the point.
                let first = |most: i32, ends: &dyn Fn(i32) -> Option<bool>| { let (mut a, mut b) = (0, most - 1); while a < b { let m = (a + b) / 2; if ends(m)? { b = m } else { a = m + 1 } } Some(a) };
                let r = first(rows, &|r| Some(rect(&cell(r, 0)?)?[3] > y))?;
                let c = first(columns, &|c| Some(rect(&cell(r, c)?)?[2] > x))?;
                here = cell(r, c);
            }
            // From what the part shows first to the one that is meant. A hidden row in between leaves it short of it or beyond.
            let (mut r, mut c) = (1.min(rows - 1), 1.min(columns - 1));
            for _ in 0..6 {
                let Some(e) = cell(r, c) else { break };
                let Some((column, row)) = e.CurrentName().ok().and_then(|n| crate::cell::address(&n.to_string())) else { break };
                if spans(&e, (column, row), meant) { there = Some(e); break; }
                let next = ((r as i64 + meant.1 as i64 - row as i64).clamp(0, rows as i64 - 1) as i32, (c as i64 + meant.0 as i64 - column as i64).clamp(0, columns as i64 - 1) as i32);
                if next == (r, c) { break; }
                (r, c) = next;
            }
        }
        let tell = |e: &IUIAutomationElement| { let name = e.CurrentName().ok()?.to_string(); crate::cell::address(&name)?;
            Some(Cell { name, holds: e.GetCurrentPropertyValue(UIA_ValueValuePropertyId).ok().and_then(|v| words(&v)).unwrap_or_default(), at: rect(e)? }) };
        Some((tell(&here?)?, there.as_ref().and_then(tell).filter(|c| c.at[2] > c.at[0] && c.at[3] > c.at[1])))
    })
}
/// Whether a cell of Excel is the one with this address, or a merged one that it is a part of.
unsafe fn spans(e: &IUIAutomationElement, (column, row): (u32, u32), meant: (u32, u32)) -> bool {
    let (high, wide) = e.GetCurrentPatternAs::<IUIAutomationGridItemPattern>(UIA_GridItemPatternId).and_then(|i| Ok((i.CurrentRowSpan()?, i.CurrentColumnSpan()?))).unwrap_or((1, 1));
    meant.0 >= column && meant.1 >= row && meant.0 < column + wide.max(1) as u32 && meant.1 < row + high.max(1) as u32
}
/// What each field that can be written in holds, also an empty one. None for one that does not tell, such as for a password.
pub fn fields(window: usize) -> Vec<Option<String>> {
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(two) = windows_core::Interface::cast::<IUIAutomation2>(&uia) { let _ = two.SetAutoSetFocus(false); }
        let wants = uia.CreateCacheRequest().ok()?;
        for p in NEEDED { wants.AddProperty(p).ok()?; }
        let found = uia.ElementFromHandle(HWND(window as _)).ok()?.FindAllBuildCache(TreeScope_Descendants, &uia.ControlViewCondition().ok()?, &wants).ok()?;
        Some((0..found.Length().ok()?).filter_map(|n| found.GetElement(n).ok()).filter_map(|e| {
            if yes(&e, UIA_IsPasswordPropertyId) { return Some(None); }
            let writes = yes(&e, UIA_IsValuePatternAvailablePropertyId) && !yes(&e, UIA_ValueIsReadOnlyPropertyId);
            writes.then(|| e.GetCachedPropertyValue(UIA_ValueValuePropertyId).ok().map(|v| words(&v).unwrap_or_default()))
        }).collect())
    }).unwrap_or_default()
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
/// Where the selected drawings of these windows lie, such as a chart or a picture that shows handles to drag: left, top, right, low.
/// Cells, lists, tabs and buttons can be selected as well, but have no handles.
pub fn framed(windows: &[usize]) -> Vec<[i32; 4]> {
    let list: Vec<usize> = windows.iter().map(|w| crate::quiet::cells(*w).unwrap_or(*w)).collect();
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(two) = windows_core::Interface::cast::<IUIAutomation2>(&uia) { let _ = two.SetAutoSetFocus(false); }
        let wants = uia.CreateCacheRequest().ok()?;
        for p in [UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_IsOffscreenPropertyId, UIA_IsSelectionItemPatternAvailablePropertyId, UIA_SelectionItemIsSelectedPropertyId] { wants.AddProperty(p).ok()?; }
        let selected = uia.CreatePropertyCondition(UIA_SelectionItemIsSelectedPropertyId, &VARIANT::from(true)).ok()?;
        let walk = uia.ControlViewWalker().ok()?;
        let mut out = vec![];
        for w in list {
            let Ok(found) = uia.ElementFromHandle(HWND(w as _)).and_then(|root| root.FindAllBuildCache(TreeScope_Descendants, &selected, &wants)) else { continue };
            for n in 0..found.Length().unwrap_or(0) {
                let Ok(e) = found.GetElement(n) else { continue };
                let (Ok(r), Ok(kind)) = (e.CachedBoundingRectangle(), e.CachedControlType()) else { continue };
                if [UIA_PaneControlTypeId, UIA_DataItemControlTypeId, UIA_ListItemControlTypeId, UIA_TabItemControlTypeId, UIA_TreeItemControlTypeId, UIA_MenuItemControlTypeId, UIA_RadioButtonControlTypeId, UIA_ButtonControlTypeId, UIA_HeaderItemControlTypeId].contains(&kind) { continue; }
                if e.CachedIsOffscreen().is_ok_and(|o| o.as_bool()) { continue; }
                let mut these = vec![[r.left, r.top, r.right, r.bottom]];
                // With only its legend selected, a chart still shows its own handles. Once a cell is selected instead, Excel still
                // says so of the ground of the chart, but not of the chart itself.
                let (mut inner, mut shows) = (e, true);
                for _ in 0..3 {
                    let Ok(up) = walk.GetParentElementBuildCache(&inner, &wants) else { break };
                    if yes(&up, UIA_IsSelectionItemPatternAvailablePropertyId) && up.CachedControlType().is_ok_and(|k| k != UIA_PaneControlTypeId) {
                        shows = kind != UIA_GroupControlTypeId || yes(&up, UIA_SelectionItemIsSelectedPropertyId);
                        if let Ok(r) = up.CachedBoundingRectangle() { these.push([r.left, r.top, r.right, r.bottom]); }
                    }
                    inner = up;
                }
                if shows { out.append(&mut these); }
            }
        }
        Some(out)
    }).unwrap_or_default()
}
/// Whether something laid over a cell hides a part of it that can be read.
fn hides(over: [i32; 4], [l, t, r, b]: [i32; 4]) -> bool {
    let (wide, high) = (over[2].min(r) - over[0].max(l), over[3].min(b) - over[1].max(t));
    r > l && b > t && wide > 4 && high * 3 > b - t
}
/// The cells that hold something and lie under the selected drawing of this window, such as a chart: the name and value of each,
/// and how far it has to go to the right or down to leave them all free.
pub fn covered(window: usize) -> (Vec<(String, String)>, [i32; 2]) {
    let Some(over) = framed(&[window]).into_iter().max_by_key(|f| (f[2] - f[0]) as i64 * (f[3] - f[1]) as i64) else { return Default::default() };
    let from = crate::quiet::cells(window).unwrap_or(window);
    aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(two) = windows_core::Interface::cast::<IUIAutomation2>(&uia) { let _ = two.SetAutoSetFocus(false); }
        let wants = uia.CreateCacheRequest().ok()?;
        for p in [UIA_BoundingRectanglePropertyId, UIA_NamePropertyId, UIA_ValueValuePropertyId, UIA_IsOffscreenPropertyId] { wants.AddProperty(p).ok()?; }
        let kind = |k: UIA_CONTROLTYPE_ID| uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(k.0));
        let cell = uia.CreateOrCondition(&kind(UIA_DataItemControlTypeId).ok()?, &kind(UIA_HeaderItemControlTypeId).ok()?).ok()?;
        let found = uia.ElementFromHandle(HWND(from as _)).ok()?.FindAllBuildCache(TreeScope_Descendants, &cell, &wants).ok()?;
        let (mut out, mut go) = (vec![], [0, 0]);
        for n in 0..found.Length().unwrap_or(0) {
            let Ok(e) = found.GetElement(n) else { continue };
            let Ok(r) = e.CachedBoundingRectangle() else { continue };
            if !hides(over, [r.left, r.top, r.right, r.bottom]) || yes(&e, UIA_IsOffscreenPropertyId) { continue; }
            let value = e.GetCachedPropertyValue(UIA_ValueValuePropertyId).ok().and_then(|v| words(&v)).unwrap_or_default();
            if value.trim().is_empty() { continue; }
            out.push((e.CachedName().map(|n| n.to_string()).unwrap_or_default(), value.trim().to_string()));
            go = [go[0].max(r.right - over[0]), go[1].max(r.bottom - over[1])];
        }
        Some((out, go))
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
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindowUnicode, SendMessageTimeoutW, SMTO_ABORTIFHUNG};
    const EM_SETSEL: u32 = 0xB1;
    const EM_REPLACESEL: u32 = 0xC2;
    let own = typed_in(e.CurrentNativeWindowHandle().map(|h| h.0 as usize).unwrap_or(0));
    if own != 0 && crate::quiet::class(own).eq_ignore_ascii_case("edit") && IsWindowUnicode(own as _) != 0 {
        let (wide, mut r): (Vec<u16>, usize) = (text.encode_utf16().chain([0]).collect(), 0);
        let tell = |m: u32, w: usize, l: isize, r: &mut usize| SendMessageTimeoutW(own as _, m, w, l, SMTO_ABORTIFHUNG, 1000, r) != 0;
        if tell(EM_SETSEL, 0, -1, &mut r) && tell(EM_REPLACESEL, 1, wide.as_ptr() as isize, &mut r) && v.CurrentValue()?.to_string() == text { return Ok(()); }
    }
    if own != 0 && picked(own, text) { return Ok(()); }
    v.SetValue(&windows_core::BSTR::from(text))
}
/// The field inside a box that has both a field and a list, such as the one for a file's name. Any other window is itself.
unsafe fn typed_in(own: usize) -> usize {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowExW;
    let mut at = own;
    for _ in 0..3 {
        if at == 0 || !["combobox", "comboboxex32"].contains(&crate::quiet::class(at).to_lowercase().as_str()) { break; }
        let inner = ["Edit", "ComboBox"].iter().map(|n| { let n: Vec<u16> = n.encode_utf16().chain([0]).collect(); FindWindowExW(at as _, std::ptr::null_mut(), n.as_ptr(), std::ptr::null()) as usize }).find(|w| *w != 0);
        let Some(inner) = inner else { break };
        at = inner;
    }
    at
}
/// Picks a line of a list of Windows itself that takes no other text, and tells its window as a click there would. Set from outside it
/// only looks changed: Excel went on to save a CSV file while the list said Excel Workbook.
unsafe fn picked(own: usize, text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if !crate::quiet::class(own).eq_ignore_ascii_case("combobox") || GetWindowLongPtrW(own as _, GWL_STYLE) as u32 & 3 != CBS_DROPDOWNLIST as u32 { return false; }
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let ask = |to: usize, m: u32, w: usize, l: isize| { let mut r = 0usize; (SendMessageTimeoutW(to as _, m, w, l, SMTO_ABORTIFHUNG, 1000, &mut r) != 0).then_some(r as isize) };
    let Some(line) = ask(own, CB_FINDSTRINGEXACT, usize::MAX, wide.as_ptr() as isize).filter(|n| *n >= 0) else { return false };
    let (over, id) = (GetParent(own as _) as usize, GetDlgCtrlID(own as _) as usize & 0xffff);
    if ask(own, CB_SETCURSEL, line as usize, 0) != Some(line) { return false; }
    for what in [CBN_SELENDOK, CBN_SELCHANGE] { ask(over, WM_COMMAND, (what as usize) << 16 | id, own as isize); }
    true
}
/// The window of a field in the ribbon of Office, such as a font size or the width of a chart. It only shows what is put into it until
/// Enter is pressed there. Not of a field to search in, where Enter would carry out what was found.
unsafe fn ribbon(e: &IUIAutomationElement) -> Option<usize> {
    let own = |e: &IUIAutomationElement| e.CurrentNativeWindowHandle().map(|h| h.0 as usize).ok().filter(|w| *w != 0 && crate::quiet::class(*w).eq_ignore_ascii_case("RICHEDIT60W"));
    let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
    let walk = uia.ControlViewWalker().ok()?;
    let kind = e.CurrentControlType().ok()?;
    if !e.CurrentClassName().is_ok_and(|n| n.to_string().starts_with("NetUI")) { return None; }
    if kind == UIA_SpinnerControlTypeId { return own(e); }
    if kind == UIA_ComboBoxControlTypeId { return own(&walk.GetFirstChildElement(e).ok()?); }
    let up = walk.GetParentElement(e).ok()?;
    if up.CurrentControlType().is_ok_and(|k| k == UIA_ComboBoxControlTypeId) { own(e) } else { None }
}
/// A message to one part of a window, which needs neither the keyboard nor the front.
unsafe fn tell(own: usize, what: u32, w: usize, l: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG};
    SendMessageTimeoutW(own as _, what, w, l, SMTO_ABORTIFHUNG, 1000, &mut 0usize);
}
unsafe fn put(e: &IUIAutomationElement, how: Ways, value: &str) -> windows::core::Result<Used> {
    if how.write {
        let v = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?;
        if e.CurrentControlType()? == UIA_DocumentControlTypeId && !v.CurrentValue()?.to_string().trim().is_empty() {
            return Ok(Used::No("This is a document with text in it, and all of that would be gone. Click where the new text belongs, or select what is to be replaced, and use type.".into()));
        }
        let own = ribbon(e);
        // A size, unlike a font, is only taken from a field that has the cursor.
        if let Some(own) = own.filter(|_| e.CurrentControlType().is_ok_and(|k| k == UIA_SpinnerControlTypeId)) { crate::quiet::give(own); std::thread::sleep(Duration::from_millis(250)); }
        write(e, &v, value)?;
        for _ in 0..8 { if v.CurrentValue()?.to_string() == value { break; } std::thread::sleep(Duration::from_millis(20)); }
        // Only the character: the key itself would reach the sheet as well and move the selection there.
        if let Some(own) = own { std::thread::sleep(Duration::from_millis(60)); tell(own, windows_sys::Win32::UI::WindowsAndMessaging::WM_CHAR, 13, 0x1C_0001); std::thread::sleep(Duration::from_millis(150)); }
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
/// Whether this is a field for the title, the author or the like in a window for saving, which is only text until it has the cursor.
unsafe fn dormant(e: &IUIAutomationElement) -> bool {
    e.CachedControlType().is_ok_and(|k| k == UIA_EditControlTypeId) && e.CurrentClassName().is_ok_and(|n| n.to_string() == "MetadataDisplayElement")
}
/// Whether it is such a field that is open for writing already.
unsafe fn woken(e: &IUIAutomationElement) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetParent;
    let mut at = e.CurrentNativeWindowHandle().map(|h| h.0 as usize).unwrap_or(0);
    let kind = crate::quiet::class(at).to_lowercase();
    if at == 0 || kind != "edit" && !kind.starts_with("richedit") { return false; }
    for _ in 0..6 {
        at = GetParent(at as _) as usize;
        // The field for the name of the file is in a box with a list.
        match crate::quiet::class(at).as_str() { "DUIViewWndClassName" => return true, "ComboBox" | "ComboBoxEx32" | "" => return false, _ => {} }
    }
    false
}
/// The lines of a list of Windows itself that takes no other text. It opens in a window of its own, which not every picture shows.
unsafe fn choices(e: &IUIAutomationElement) -> Option<Vec<String>> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let own = e.CurrentNativeWindowHandle().ok()?.0 as usize;
    if own == 0 || !crate::quiet::class(own).eq_ignore_ascii_case("combobox") || GetWindowLongPtrW(own as _, GWL_STYLE) as u32 & 3 != CBS_DROPDOWNLIST as u32 { return None; }
    if GetWindowLongPtrW(own as _, GWL_STYLE) as u32 & (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE) as u32 != 0 && GetWindowLongPtrW(own as _, GWL_STYLE) as u32 & CBS_HASSTRINGS as u32 == 0 { return None; }
    let ask = |m: u32, w: usize, l: isize| { let mut r = 0usize; (SendMessageTimeoutW(own as _, m, w, l, SMTO_ABORTIFHUNG, 500, &mut r) != 0).then_some(r as isize) };
    let count = ask(CB_GETCOUNT, 0, 0).filter(|n| (1..=60).contains(n))?;
    (0..count as usize).map(|n| {
        let long = ask(CB_GETLBTEXTLEN, n, 0).filter(|l| (0..400).contains(l))?;
        let mut text = vec![0u16; long as usize + 2];
        let got = ask(CB_GETLBTEXT, n, text.as_mut_ptr() as isize).filter(|g| (0..=long).contains(g))?;
        Some(String::from_utf16_lossy(&text[..got as usize]))
    }).collect()
}
const DORMANT: &str = "A click does not open it for writing, and what you type would go into the file name. Put text in with use_control, by this name and with a value";
/// Goes to it with the Tab key, which opens it for writing where a click from outside does not, and puts the text in.
unsafe fn rouse(e: &IUIAutomationElement, value: &str) -> windows::core::Result<Used> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, PostMessageW, SendMessageTimeoutW, GA_ROOT, SMTO_ABORTIFHUNG, WM_GETTEXT, WM_KEYDOWN, WM_KEYUP};
    const TAB: usize = 9;
    let r = e.CurrentBoundingRectangle()?;
    let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    let (walk, mut up, mut own) = (uia.RawViewWalker()?, e.clone(), 0usize);
    for _ in 0..12 {
        up = walk.GetParentElement(&up)?;
        own = up.CurrentNativeWindowHandle().map(|h| h.0 as usize).unwrap_or(0);
        if own != 0 && crate::quiet::class(own) == "DirectUIHWND" { break; }
        own = 0;
    }
    if own == 0 { return Ok(Used::No("It did not open for writing.".into())); }
    let dialog = GetAncestor(own as _, GA_ROOT) as usize;
    let tab = || { PostMessageW(own as _, WM_KEYDOWN, TAB, 0x0F_0001); PostMessageW(own as _, WM_KEYUP, TAB, 0xC00F_0001u32 as i32 as isize); };
    for n in 0..15 {
        // It may have the cursor already.
        if n == 1 { crate::quiet::give(own); }
        let was = crate::quiet::focus(dialog);
        if n > 0 { tab(); }
        for _ in 0..15 { if n == 0 { break; } std::thread::sleep(Duration::from_millis(20)); if crate::quiet::focus(dialog) != was { break; } }
        // Some names, as those of the authors, first give it to a frame and then to the field in it.
        std::thread::sleep(Duration::from_millis(30));
        let Some(field) = crate::quiet::focus(dialog).filter(|f| { let c = crate::quiet::class(*f).to_lowercase(); c == "edit" || c.starts_with("richedit") }) else { continue };
        let at = crate::quiet::frame(field);
        let (x, y) = (at[0] + at[2] / 2, at[1] + at[3] / 2);
        if x < r.left || x > r.right || y < r.top - 4 || y > r.bottom + 4 { continue; }
        let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
        tell(field, 0xB1, 0, -1);
        tell(field, 0xC2, 1, wide.as_ptr() as isize);
        let mut now = [0u16; 512];
        let mut n = 0usize;
        SendMessageTimeoutW(field as _, WM_GETTEXT, now.len(), now.as_mut_ptr() as isize, SMTO_ABORTIFHUNG, 1000, &mut n);
        // It is only taken once the cursor leaves it.
        tab();
        std::thread::sleep(Duration::from_millis(120));
        return Ok(Used::Holds(String::from_utf16_lossy(&now[..n.min(now.len())])));
    }
    Ok(Used::No("It did not open for writing.".into()))
}
/// Uses the thing that is the same as `c`: presses it, or puts a value into it. It needs no mouse, and the window may be behind others.
pub fn work(windows: &[usize], c: &Control, value: Option<&str>) -> Used { use_it(windows, c, value, false) }
fn use_it(windows: &[usize], c: &Control, value: Option<&str>, click: bool) -> Used {
    let (list, c, value) = (windows.to_vec(), c.clone(), value.map(String::from));
    let value_given = value.is_some();
    // 0 while it still looks for it, 1 once it is being used, 2 if it was given up before that. Only one of the two can come first.
    let state = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    let (mine, order) = (state.clone(), std::sync::atomic::Ordering::SeqCst);
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let done = (|| unsafe {
            let all = gather(&list).ok()?;
            let (now, e, how) = all.into_iter().filter(|(n, ..)| n.name == c.name && n.kind == c.kind).min_by_key(|(n, ..)| (n.at.0 - c.at.0).abs() + (n.at.1 - c.at.1).abs())?;
            if mine.compare_exchange(0, 1, order, order).is_err() { return None; }
            if now.off { return Some(Used::No("It is switched off.".into())); }
            // Meant as the key. Put in as text, it would become the name of the file.
            if how.select && value.as_ref().is_some_and(|v| ["ctrl", "control"].contains(&v.trim().to_lowercase().as_str())) { return added(&e).ok().map(Used::Holds); }
            Some(match &value { Some(v) if dormant(&e) || woken(&e) => rouse(&e, v), Some(v) => put(&e, how, v), None => match choices(&e).filter(|_| !click) { Some(all) => Ok(Used::No(format!("It is a list. Call this again with one of these as the value: {}.", all.join("; ")))), None => push(&e, how) } }.unwrap_or_else(|e| Used::No(format!("The program refused: {}.", e.message()))))
        })();
        let _ = tell.send(done.unwrap_or(Used::No("It is not there any more.".into())));
    });
    if let Ok(done) = told.recv_timeout(Duration::from_millis(1800)) { return done; }
    // A slow program may take long to say what it holds. Used later, when nobody expects it any more, a box would be ticked twice.
    if state.load(order) == 0 { if let Ok(done) = told.recv_timeout(Duration::from_millis(3000)) { return done; } }
    if state.compare_exchange(0, 2, order, order).is_ok() { return Used::No("Nothing was done: the program is too slow to answer right now. Wait a moment and do it again.".into()); }
    if value_given { return told.recv_timeout(Duration::from_millis(5000)).unwrap_or(Used::Busy); }
    Used::Busy
}
/// Presses what is at a point, for a program that takes no clicks from outside. False for a canvas, a field, or if there is nothing to press.
pub fn press_at(windows: &[usize], x: i32, y: i32) -> bool {
    let inside = |c: &Control| (c.at.0 - x).abs() * 2 <= c.size.0 && (c.at.1 - y).abs() * 2 <= c.size.1;
    let Some(c) = controls(windows).into_iter().filter(inside).min_by_key(|c| c.size.0 as i64 * c.size.1 as i64) else { return false };
    !c.off && matches!(use_it(windows, &c, None, true), Used::Done | Used::Busy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn the_switch_of_a_row_is_found_from_what_is_drawn_for_it() {
        let c = |name: &str, x: i32, y: i32, size: (i32, i32)| Control { kind: "switch".into(), name: name.into(), at: (x, y), size, value: None, off: false, on: true };
        // The real one is a pixel large, as in Tephra's own settings.
        let all = [c("Start by voice", 740, 370, (1, 1)), c("Talk back", 740, 420, (1, 1)), c("Large", 200, 700, (40, 20))];
        assert_eq!(nearest(&all, (755, 375)).map(|c| c.name.as_str()), Some("Start by voice"));
        assert_eq!(nearest(&all, (752, 418)).map(|c| c.name.as_str()), Some("Talk back"));
        assert!(nearest(&all, (400, 375)).is_none() && nearest(&all, (740, 560)).is_none());
    }
    #[test]
    fn a_chart_hides_a_cell_it_lies_on() {
        let cell = [170, 380, 390, 400];
        assert!(super::hides([375, 391, 1085, 818], cell), "the number at the right end");
        assert!(!super::hides([392, 391, 1085, 818], cell), "beside it");
        assert!(!super::hides([375, 398, 1085, 818], cell), "only at its low edge");
    }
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
        crate::quiet::text(e, "Köln 2", Duration::from_millis(5), &|| false).unwrap();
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
