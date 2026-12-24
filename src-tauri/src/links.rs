//! Keeps the window on Tephra. Links to web pages open in the browser, and nothing else can replace the app.

use tauri::{plugin::{Builder, TauriPlugin}, Runtime, Url};

fn is_app(url: &Url) -> bool {
    let home = matches!(url.path(), "" | "/" | "/index.html");
    let own = match (url.scheme(), url.host_str(), url.port()) {
        ("http" | "https", Some("tauri.localhost"), None) | ("tauri", Some("localhost"), None) => true,
        ("http", Some("127.0.0.1"), Some(5183)) => cfg!(debug_assertions),
        _ => false,
    };
    own && home || url.as_str() == "about:blank"
}

fn is_web(url: &Url) -> bool {
    let own = url.host_str() == Some("tauri.localhost") || cfg!(debug_assertions) && url.port() == Some(5183);
    matches!(url.scheme(), "http" | "https") && !own
}

fn open(url: &Url) {
    #[cfg(windows)]
    let mut command = { let mut c = std::process::Command::new("rundll32.exe"); c.arg("url.dll,FileProtocolHandler"); c };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    let _ = command.arg(url.as_str()).spawn();
}

/// Empties the web cache, so that a preview always shows the files as they are now.
#[tauri::command]
pub async fn forget_pages(window: tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        let (done, wait) = std::sync::mpsc::channel();
        let asked = window.with_webview(move |view| { let _ = clear_cache(view, done); });
        if asked.is_ok() { let _ = wait.recv_timeout(std::time::Duration::from_secs(2)); }
    }
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
fn clear_cache(view: tauri::webview::PlatformWebview, done: std::sync::mpsc::Sender<()>) -> windows_core::Result<()> {
    use webview2_com::{ClearBrowsingDataCompletedHandler, Microsoft::Web::WebView2::Win32::*};
    use windows_core::Interface;
    unsafe {
        let profile = view.controller().CoreWebView2()?.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile2>()?;
        profile.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, &ClearBrowsingDataCompletedHandler::create(Box::new(move |_| { let _ = done.send(()); Ok(()) })))
    }
}

/// Lets the app itself hear the microphone without a browser question. Pages in the preview still get none.
pub fn allow_microphone(app: &tauri::App) {
    #[cfg(windows)]
    if let Some(window) = tauri::Manager::get_webview_window(app, "main") {
        let _ = window.with_webview(|view| { let _ = answer_microphone(view); });
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
fn answer_microphone(view: tauri::webview::PlatformWebview) -> windows_core::Result<()> {
    use webview2_com::{take_pwstr, Microsoft::Web::WebView2::Win32::*, PermissionRequestedEventHandler};
    let answer = PermissionRequestedEventHandler::create(Box::new(|_, asked| {
        let Some(asked) = asked else { return Ok(()) };
        let (mut kind, mut from) = (COREWEBVIEW2_PERMISSION_KIND::default(), windows_core::PWSTR::null());
        unsafe {
            asked.PermissionKind(&mut kind)?;
            asked.Uri(&mut from)?;
            if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE && Url::parse(&take_pwstr(from)).is_ok_and(|u| is_app(&u)) {
                asked.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
            }
        }
        Ok(())
    }));
    unsafe { view.controller().CoreWebView2()?.add_PermissionRequested(&answer, &mut 0) }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("links").on_navigation(|_, url| {
        if is_web(url) { open(url); }
        is_app(url)
    }).build()
}

/// Opens File Explorer, in a folder if there is one. The path is a single argument, never a command.
#[tauri::command]
pub fn explore(folder: String) -> Result<(), String> {
    let mut explorer = std::process::Command::new("explorer.exe");
    if std::path::Path::new(&folder).is_dir() { explorer.arg(folder.replace('/', "\\")); }
    explorer.spawn().map(|_| ()).map_err(|e| format!("File Explorer did not open: {e}"))
}

#[cfg(test)]
mod links_tests {
    use super::*;

    #[test]
    fn links_never_replace_the_app() {
        for (link, app, web) in [
            ("http://tauri.localhost/", true, false),
            ("tauri://localhost/", true, false),
            ("http://127.0.0.1:8090/", false, true),
            ("http://localhost:8090/index.html", false, true),
            ("https://example.com/a?b=c&d", false, true),
            ("http://tauri.localhost/src/main.js", false, false),
            ("file:///C:/Windows/System32/calc.exe", false, false),
            ("ms-settings:display", false, false),
        ] {
            let url = Url::parse(link).unwrap();
            assert_eq!((is_app(&url), is_web(&url)), (app, web), "{link}");
        }
    }
}
