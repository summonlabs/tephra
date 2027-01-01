//! Opens programs and puts their windows somewhere, so that a model needs neither the taskbar nor the user's mouse for it.
use std::path::{Path, PathBuf};
use std::{fs, thread::sleep, time::Duration};
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::*};

/// Strips a leading vendor prefix ("microsoft " or "ms ") when non-empty remainder exists.
pub fn strip_vendor(words: &str) -> &str {
    words.strip_prefix("microsoft ").or_else(|| words.strip_prefix("ms ")).filter(|s| !s.is_empty()).unwrap_or(words)
}

/// The shortcut in the Start menu that fits best: the one named just so, else the shortest name with these words in it.
pub fn shortcut(folders: &[PathBuf], words: &str) -> Option<PathBuf> {
    fn walk(folder: &Path, deep: usize, found: &mut Vec<PathBuf>) {
        for e in fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()) {
            if e.is_dir() { if deep > 0 { walk(&e, deep - 1, found); } }
            else if e.extension().and_then(|x| x.to_str()).is_some_and(|x| ["lnk", "url"].contains(&x.to_lowercase().as_str())) { found.push(e); }
        }
    }
    let mut all = vec![];
    for f in folders { walk(f, 4, &mut all); }
    let name = |p: &PathBuf| p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let pick = |q: &str| {
        all.iter()
            .filter(|p| { let n = name(p); n.contains(q) && !n.contains("uninstall") })
            .min_by_key(|p| { let n = name(p); (n != q, n.len()) })
            .cloned()
    };
    let lower = words.trim().to_lowercase();
    let short = strip_vendor(&lower);
    pick(&lower).or_else(|| (short != lower).then(|| pick(short)).flatten())
}
/// Finds an app in what `start_apps` lists: by its whole name, or else by a part of it.
pub fn match_start_app(listing: &str, words: &str, whole: bool) -> Option<(String, String)> {
    let lower = words.trim().to_lowercase();
    let short = strip_vendor(&lower);
    if short.is_empty() { return None; }
    listing.lines().filter_map(|l| l.split_once('\t')).map(|(name, id)| (name.trim(), id.trim())).filter_map(|(name, id)| {
        let n = name.to_lowercase();
        let fits = if whole { strip_vendor(&n) == short } else { n.contains(short) };
        (fits && !id.is_empty() && !n.contains("uninstall")).then(|| ((n != lower, !n.starts_with(short), n.len()), (name.to_string(), id.to_string())))
    }).min_by_key(|(order, _)| *order).map(|(_, app)| app)
}
/// All apps of the Start menu, one `Name\tAppID` on a line. Those from the Store have no shortcut there.
pub fn start_apps() -> String {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("powershell.exe")
        .creation_flags(NO_WINDOW)
        .args(["-NoProfile", "-NonInteractive", "-Command", "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { \"$($_.Name)`t$($_.AppID)\" }"])
        .output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}
/// Launches a Store/MSIX app by its `shell:AppsFolder` AppID.
pub fn open_app(app_id: &str) -> bool {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (what, verb) = (wide(&format!("shell:AppsFolder\\{app_id}")), wide("open"));
    unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), what.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNOACTIVATE) as isize > 32 }
}
pub fn start_menu() -> Vec<PathBuf> {
    ["APPDATA", "ProgramData"].iter().filter_map(std::env::var_os).map(|f| PathBuf::from(f).join("Microsoft/Windows/Start Menu/Programs")).collect()
}
/// A place of Windows that is no program, by the title of its window and by the name it is opened with.
pub fn spot(words: &str) -> Option<(&'static str, &'static str)> {
    let w = words.trim().to_lowercase();
    let w = w.strip_prefix("the ").unwrap_or(&w);
    let w = w.strip_prefix("my ").unwrap_or(w);
    Some(match w.strip_suffix(" folder").unwrap_or(w) {
        "recycle bin" | "recyclebin" | "recycling bin" | "trash" | "trash bin" => ("recycle bin", "shell:RecycleBinFolder"),
        "downloads" | "download" => ("downloads", "shell:Downloads"),
        "documents" => ("documents", "shell:Personal"),
        "pictures" => ("pictures", "shell:My Pictures"),
        "this pc" | "my computer" => ("this pc", "shell:MyComputerFolder"),
        _ => return None,
    })
}
pub fn open_spot(id: &str) -> bool { std::process::Command::new("explorer.exe").arg(id).spawn().is_ok() }
/// Starts what a shortcut stands for.
pub fn open(shortcut: &Path) -> bool {
    // Its shortcut names no program, and nothing came of it: three times, and 25 seconds each, in the user's try of 2027-01-01.
    if shortcut.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("file explorer")) { return std::process::Command::new("explorer.exe").spawn().is_ok(); }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (what, verb) = (wide(&shortcut.to_string_lossy()), wide("open"));
    unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), what.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNOACTIVATE) as isize > 32 }
}

/// Where a window goes on a screen. What is left out stays as it is, or goes to the middle, and everything fits on the screen.
/// `asked` is x, y, width and height as seen in a picture of that screen, which is `scale` times smaller.
pub fn fit(screen: [i32; 4], scale: f64, now: [i32; 4], asked: [Option<f64>; 4]) -> [i32; 4] {
    let real = |n: Option<f64>| n.map(|n| n * scale);
    let (mut wide, mut high) = match (real(asked[2]), real(asked[3])) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * now[3] as f64 / now[2].max(1) as f64),
        (None, Some(h)) => (h * now[2] as f64 / now[3].max(1) as f64, h),
        (None, None) => (now[2] as f64, now[3] as f64),
    };
    let over = (wide / screen[2] as f64).max(high / screen[3] as f64);
    if over > 1.0 { wide /= over; high /= over; }
    let (wide, high) = (wide.max(200.0), high.max(120.0));
    let at = |asked: Option<f64>, all: i32, takes: f64| real(asked).unwrap_or((all as f64 - takes) / 2.0).min(all as f64 - takes).max(0.0);
    [screen[0] + at(asked[0], screen[2], wide) as i32, screen[1] + at(asked[1], screen[3], high) as i32, wide as i32, high as i32]
}
/// Puts a window there without bringing it to the front. Twice, as a program may change its size when the new screen shows
/// things at another size.
pub fn put(window: usize, [x, y, wide, high]: [i32; 4]) {
    unsafe {
        if IsIconic(window as _) != 0 || IsZoomed(window as _) != 0 { ShowWindowAsync(window as _, SW_SHOWNOACTIVATE); sleep(Duration::from_millis(400)); }
        for _ in 0..2 { SetWindowPos(window as _, std::ptr::null_mut(), x, y, wide, high, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS); sleep(Duration::from_millis(350)); }
    }
}
/// Fills the screen the window is on. It comes to the front with that. Returns whether it is now maximized.
pub fn fill(window: usize) -> bool {
    unsafe { ShowWindowAsync(window as _, SW_MAXIMIZE); }
    for _ in 0..30 { if unsafe { IsZoomed(window as _) } != 0 { break; } sleep(Duration::from_millis(50)); }
    if unsafe { IsZoomed(window as _) } == 0 {
        unsafe { PostMessageW(window as _, WM_SYSCOMMAND, SC_MAXIMIZE as usize, 0); }
        for _ in 0..20 { if unsafe { IsZoomed(window as _) } != 0 { break; } sleep(Duration::from_millis(50)); }
    }
    let zoomed = unsafe { IsZoomed(window as _) } != 0;
    if zoomed { sleep(Duration::from_millis(350)); }
    zoomed
}
/// How a screen lies to the main one, in words.
pub fn lies(main: [i32; 4], s: [i32; 4]) -> String {
    let side = if s[0] >= main[0] + main[2] { "to the right of screen 1" } else if s[0] + s[2] <= main[0] { "to the left of screen 1" } else if s[1] >= main[1] + main[3] { "below screen 1" } else { "above screen 1" };
    format!("{side}{}", if s[3] > s[2] { " and stands upright" } else { "" })
}

/// Windows' own parts, which the user works with: the taskbar, the desktop, the Start menu and its search.
pub fn system(class: &str) -> bool {
    ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Progman", "WorkerW", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow", "TaskListThumbnailWnd", "ForegroundStaging", "TopLevelWindowForOverflowXamlIsland"].contains(&class)
}

/// Whether this runs on the desktop that the user sees. If Windows does not say, it does.
pub fn users_desktop() -> bool {
    use windows_sys::Win32::System::{StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME}, Threading::GetCurrentThreadId};
    let (mut name, mut size) = ([0u16; 128], 0u32);
    let told = unsafe { GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()) as _, UOI_NAME, name.as_mut_ptr() as _, size_of_val(&name) as u32, &mut size) } != 0;
    !told || String::from_utf16_lossy(&name).trim_end_matches('\0').eq_ignore_ascii_case("default")
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: [i32; 4] = [0, 0, 3840, 2160];
    const RIGHT: [i32; 4] = [3840, -300, 1440, 2560];

    /// The tests run on a desktop of their own, where OSDCM_RUN is set.
    #[test]
    fn places_of_windows_have_names() {
        for w in ["Recycle Bin", "the recycle bin", "my trash"] { assert_eq!(spot(w).map(|s| s.0), Some("recycle bin"), "{w}"); }
        assert_eq!(spot("my downloads folder").map(|s| s.0), Some("downloads"));
        for w in ["recycle bin cleaner", "excel", "documents.docx", "", "folder", "the"] { assert!(spot(w).is_none(), "{w}"); }
    }
    #[test]
    fn a_hidden_desktop_is_not_the_users() {
        assert_eq!(users_desktop(), std::env::var_os("OSDCM_RUN").is_none());
    }
    #[test]
    fn a_window_goes_where_it_is_asked_to() {
        // Small, at the top of the upright screen, in points of its picture of 900 x 1600.
        assert_eq!(fit(RIGHT, 1.6, [300, 200, 3096, 1787], [None, Some(0.0), Some(800.0), Some(500.0)]), [3920, -300, 1280, 800]);
        // Only the screen is named: as large as it was, or as large as fits, with the same shape and in the middle.
        let big = fit(RIGHT, 1.6, [300, 200, 3096, 1787], [None; 4]);
        assert_eq!((big[0], big[2]), (3840, 1440));
        assert!((big[3] - 831).abs() <= 1 && big[1] > -300);
        // Past the edge is on the edge.
        assert_eq!(fit(MAIN, 2.4, [0, 0, 800, 600], [Some(5000.0), Some(-50.0), None, None]), [3040, 0, 800, 600]);
        assert_eq!(fit(MAIN, 1.0, [0, 0, 800, 600], [None, None, Some(400.0), None])[2..], [400, 300]);
        assert_eq!(lies(MAIN, RIGHT), "to the right of screen 1 and stands upright");
    }
    #[test]
    fn the_right_shortcut_is_found() {
        let dir = std::env::temp_dir().join(format!("tephra-start-{}", std::process::id()));
        fs::create_dir_all(dir.join("Steam")).unwrap();
        for f in ["Steam/Balatro.url", "Steam/Balatro Soundtrack.url", "Uninstall Balatro.lnk", "Paint.lnk", "Excel.lnk", "Balatro notes.txt"] { fs::write(dir.join(f), "").unwrap(); }
        let found = |w: &str| shortcut(&[dir.clone()], w).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!((found("balatro"), found("sound"), found("microsoft excel"), found("missing")), (Some("Balatro.url".into()), Some("Balatro Soundtrack.url".into()), Some("Excel.lnk".into()), None));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_store_app_is_found_by_its_name() {
        let listing = "Paint\tMicrosoft.Paint_8wekyb3d8bbwe!App\r\nUninstall Paint\tOther.Uninstall!App\r\nPaint Shop\tShop!App\r\nCalculator\tMicrosoft.WindowsCalculator_8wekyb3d8bbwe!App\r\n";
        let found = |w: &str, whole: bool| match_start_app(listing, w, whole).map(|a| a.0);
        for w in ["paint", "ms paint", "Microsoft Paint"] { assert_eq!(found(w, true).as_deref(), Some("Paint")); }
        assert_eq!((found("shop", true), found("shop", false).as_deref()), (None, Some("Paint Shop")));
        // What stands only in the ID is no name.
        for w in ["microsoft.", "app", "uninstall", ""] { assert_eq!(found(w, false), None); }
    }
}
