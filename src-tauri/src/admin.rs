//! Running Tephra as administrator. Windows lets no ordinary program click or type into one that runs as
//! administrator, so without this the model cannot use such an app, for example a game started by a Steam that does.

use std::{fs, os::windows::ffi::OsStrExt, path::PathBuf, time::Duration};
use tauri::AppHandle;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
    System::Threading::{OpenProcess, OpenProcessToken, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE},
    UI::{Shell::{IsUserAnAdmin, ShellExecuteW}, WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL}},
};

/// Holds files that must be read before there is a window: whether to run as administrator, and which copy to wait for.
fn file(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("com.summonlabs.tephra").join(name))
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Whether another program runs as administrator. One that may not even be asked does.
pub fn runs_as_admin(process: u32) -> bool {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() { return true; }
        let mut token: HANDLE = std::ptr::null_mut();
        let asked = OpenProcessToken(handle, TOKEN_QUERY, &mut token) != 0;
        CloseHandle(handle);
        if !asked { return true; }
        let (mut is, mut size) = (TOKEN_ELEVATION { TokenIsElevated: 0 }, 0);
        let told = GetTokenInformation(token, TokenElevation, &mut is as *mut _ as _, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut size) != 0;
        CloseHandle(token);
        told && is.TokenIsElevated != 0
    }
}

/// Starts Tephra again. Windows itself asks the user before anything runs as administrator. False if they say no.
fn start(admin: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let exe = exe.as_os_str();
    // A program started by an administrator is one too, unless the desktop starts it.
    let (verb, what, with) = if admin { ("runas", wide(exe), None) } else {
        let mut quoted = std::ffi::OsString::from("\"");
        quoted.push(exe);
        quoted.push("\"");
        ("open", wide("explorer.exe".as_ref()), Some(wide(&quoted)))
    };
    let verb = wide(verb.as_ref());
    let done = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), what.as_ptr(), with.as_ref().map_or(std::ptr::null(), |w| w.as_ptr()), std::ptr::null(), SW_SHOWNORMAL) };
    done as isize > 32
}

/// Runs one hidden command as administrator, after Windows has asked the user. False if they say no.
pub fn run_as_admin(program: &str, with: &str) -> bool {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, what, with) = (wide("runas"), wide(program), wide(with));
    let done = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), what.as_ptr(), with.as_ptr(), std::ptr::null(), SW_HIDE) };
    done as isize > 32
}

/// Called first. After Tephra restarted itself, this waits for the copy before it.
pub fn wait_for_last() {
    if cfg!(debug_assertions) { return; }
    // Two copies with different rights cannot share the window's data, so this one waits for the last to be gone.
    if let Some(last) = file("restart") {
        let id = fs::read_to_string(&last).ok().and_then(|s| s.trim().parse::<u32>().ok());
        let _ = fs::remove_file(&last);
        if let Some(id) = id {
            unsafe {
                let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
                if !process.is_null() { WaitForSingleObject(process, 10_000); CloseHandle(process); }
            }
            std::thread::sleep(Duration::from_millis(1200));
        }
    }
}

/// Called before the window opens. True if another copy takes over, as administrator.
pub fn hand_over() -> bool {
    // The choice belongs to the installed Tephra, not to one being worked on.
    !cfg!(debug_assertions) && file("admin").is_some_and(|f| f.exists()) && !is_admin() && start(true)
}

#[tauri::command]
pub fn admin() -> bool {
    is_admin()
}

/// Restarts Tephra with or without administrator rights and remembers the choice.
#[tauri::command(async)]
pub fn set_admin(app: AppHandle, on: bool) -> Result<(), String> {
    let (choice, last) = (file("admin").ok_or("Windows did not say where Tephra keeps its data")?, file("restart").unwrap());
    if on { fs::write(&choice, "") } else if choice.exists() { fs::remove_file(&choice) } else { Ok(()) }.map_err(|e| e.to_string())?;
    if on == is_admin() { return Ok(()); }
    fs::write(&last, std::process::id().to_string()).map_err(|e| e.to_string())?;
    if !start(on) {
        let _ = fs::remove_file(&last);
        if on { let _ = fs::remove_file(&choice); }
        return Err("Windows did not start Tephra again, so nothing was changed.".into());
    }
    app.exit(0);
    Ok(())
}
