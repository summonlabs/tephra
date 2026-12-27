//! Asks a program what is at a point of its window, the way screen readers do. It needs no mouse, so it also works in a window
//! behind others. Programs that draw everything themselves, such as most games, do not answer.
use std::{sync::mpsc, time::{Duration, Instant}};
use windows::Win32::{Foundation::{HWND, RECT}, System::{Com::*, Variant::{VARIANT, VT_BSTR}}, UI::Accessibility::*};

/// A program that is busy may take for ever.
const LONGEST: Duration = Duration::from_millis(2500);

/// What is there, in words, or nothing if the program does not say.
pub fn at(window: usize, x: i32, y: i32) -> Option<String> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let ask = || unsafe { look(window, x, y) }.ok().flatten();
        // Edge and Chrome get their page ready only once somebody asks, and answer with a bare kind until then.
        let got = match ask() {
            Some(a) if a.contains('"') => Some(a),
            Some(_) => { std::thread::sleep(Duration::from_millis(400)); ask().filter(|a| a.contains('"')) }
            None => None,
        };
        let _ = tell.send(got);
    });
    told.recv_timeout(LONGEST).ok().flatten()
}

unsafe fn look(window: usize, x: i32, y: i32) -> windows::core::Result<Option<String>> {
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
    let Some((_, e)) = best else { return Ok(None) };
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
