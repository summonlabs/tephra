//! Asks a program what is at a point of its window, the way screen readers do. It needs no mouse, so it also works in a window
//! behind others. Programs that draw everything themselves, such as most games, do not answer.
use std::{sync::mpsc, time::{Duration, Instant}};
use windows::Win32::{Foundation::{HWND, RECT}, System::{Com::*, Variant::{VARIANT, VT_BSTR}}, UI::Accessibility::*};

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
        let (_, value) = sure(window, x, y)?;
        value.SetValue(&windows_core::BSTR::from(text.as_str())).ok()?;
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

/// What is there, in words, or nothing if the program does not say.
pub fn at(window: usize, x: i32, y: i32) -> Option<String> {
    aside(move || {
        let ask = || unsafe { look(window, x, y) }.ok().flatten();
        // Edge and Chrome get their page ready only once somebody asks, and answer with a bare kind until then.
        match ask() {
            Some(a) if a.contains('"') => Some(a),
            Some(_) => { std::thread::sleep(Duration::from_millis(400)); ask().filter(|a| a.contains('"')) }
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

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
        let (w, _) = window(true);
        assert_eq!(holds(w, -2900, 165), None);
    }
}
