//! Esc twice stops the model at its work, whatever program is in front.
use serde_json::json;
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

/// Whether a model is at work, so that Esc twice has something to stop.
static WORKS: AtomicBool = AtomicBool::new(false);
static EVENTS: Mutex<Option<Channel<serde_json::Value>>> = Mutex::new(None);
fn tell(what: &str) { if let Some(c) = EVENTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { let _ = c.send(json!(what)); } }

/// Two presses within this time are one wish.
const TWICE: Duration = Duration::from_millis(700);
/// Counts presses of a key from whether it is down.
#[derive(Default)]
struct Presses { down: bool, last: Option<Instant> }
impl Presses {
    /// True at the second press in a row.
    fn look(&mut self, down: bool, now: Instant) -> bool {
        let pressed = down && !self.down;
        self.down = down;
        if !pressed { return false; }
        let twice = self.last.is_some_and(|l| now.duration_since(l) <= TWICE);
        self.last = (!twice).then_some(now);
        twice
    }
}

/// Listens from now on. The window is told "stop".
#[tauri::command]
pub fn hotkey_events(events: Channel<serde_json::Value>) {
    let first = EVENTS.lock().unwrap_or_else(|e| e.into_inner()).replace(events).is_none();
    if !first { return; }
    // Asking whether Esc is down takes nothing away from the program in front.
    std::thread::spawn(|| {
        let mut esc = Presses::default();
        loop {
            if !WORKS.load(Ordering::Relaxed) { esc = Presses::default(); std::thread::sleep(Duration::from_millis(300)); continue; }
            if esc.look(unsafe { GetAsyncKeyState(VK_ESCAPE as i32) } < 0, Instant::now()) { tell("stop"); }
            std::thread::sleep(Duration::from_millis(25));
        }
    });
}
#[tauri::command]
pub fn hotkey_works(app: tauri::AppHandle, on: bool) {
    WORKS.store(on, Ordering::Relaxed);
    if let Ok(folder) = crate::computer::folder(&app) {
        let file = crate::edge::file(&folder);
        if !on { let _ = std::fs::remove_file(file); } else if file.parent().is_some_and(std::path::Path::is_dir) { let _ = std::fs::write(file, "now"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_two_presses_close_together_stop() {
        let (mut p, t) = (Presses::default(), Instant::now());
        let at = |ms: u64| t + Duration::from_millis(ms);
        assert!(!p.look(true, at(0)) && !p.look(true, at(50)) && !p.look(false, at(100)) && p.look(true, at(300)), "held down is one press");
        assert!(!p.look(false, at(350)) && !p.look(true, at(500)), "a third one begins anew");
        assert!(!p.look(false, at(600)) && !p.look(true, at(1500)), "too late");
    }
}
