//! The user's rule, kept by Tephra itself: a model uses the screen through NVIDIA NOCA, never through scripts of its own.
//! Codex starts Tephra with --guard before every command and runs the command only if nothing here refuses it. The window
//! then ends the turn. The model is told nothing of this beforehand: the same rule in its instructions was not kept.
use serde_json::{json, Value};
use std::{collections::HashSet, fs, io::Read, path::{Path, PathBuf}};

/// The window looks for the first words of this and ends the model's turn.
const REFUSED: &str = "Refused by Tephra: only NVIDIA NOCA uses the screen here.";

/// Calls that click, type, take pictures of the screen or read text from pictures, in lower case.
const CALLS: &[&str] = &["sendinput", "mouse_event", "keybd_event", "setcursorpos", "cursor]::position", "sendkeys", "sendwait",
    "copyfromscreen", "bitblt", "printwindow", "wm_lbutton", "wm_rbutton", "wm_keydown", "wm_char", "pyautogui", "pydirectinput",
    "pynput", "pywinauto", "imagegrab", "pyscreenshot", "dxcam", "import mss", "from mss", "import keyboard", "import mouse",
    "robotjs", "nut-js", "screenshot-desktop", "gdigrab", "ddagrab",
    "easyocr", "rapidocr", "paddleocr", "tesseract", "tesserocr", "winocr", "windows.media.ocr", "keras-ocr"];
/// Programs that carry out the script they are given.
const RUNNERS: &[&str] = &["powershell", "pwsh", "python", "python3", "pythonw", "py", "uv", "node", "deno", "bun", "npx", "tsx", "cmd",
    "bash", "sh", "ruby", "perl", "cscript", "wscript", "start-process", "start", "saps", "invoke-expression", "iex", "dotnet", "go"];
const SCRIPTS: &[&str] = &["ps1", "psm1", "py", "pyw", "js", "mjs", "cjs", "ts", "vbs", "bat", "cmd", "sh", "rb", "pl", "cs", "csx", "go"];

fn calls(text: &str) -> bool { let text = text.to_lowercase(); CALLS.iter().any(|c| text.contains(c)) }

/// The words of a command, one list for each program in it. Quotes hold a word together.
pub fn programs(command: &str) -> Vec<Vec<String>> {
    let (mut all, mut words, mut word, mut quote) = (vec![], vec![], String::new(), None);
    for c in command.chars() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, c) if c.is_whitespace() || ";|&(){}=,".contains(c) => {
                if !word.is_empty() { words.push(std::mem::take(&mut word)); }
                if "\n;|&(){}=".contains(c) && !words.is_empty() { all.push(std::mem::take(&mut words)); }
            }
            (None, c) => word.push(c),
        }
    }
    if !word.is_empty() { words.push(word); }
    if !words.is_empty() { all.push(words); }
    all
}

/// The name of a program without its folder and ending.
fn name(word: &str) -> String {
    let last = word.rsplit(['\\', '/']).next().unwrap_or(word).to_lowercase();
    last.strip_suffix(".exe").unwrap_or(&last).to_string()
}

fn script(word: &str) -> bool {
    Path::new(word).extension().and_then(|e| e.to_str()).is_some_and(|e| SCRIPTS.contains(&e.to_lowercase().as_str()))
}

/// Whether a command, or a script it starts, uses the screen by itself. Reading, searching and editing such code is fine.
fn homemade(command: &str, folder: &Path, seen: &mut HashSet<PathBuf>) -> bool {
    let low = command.to_lowercase();
    // PowerShell brings such calls in by itself.
    if calls(command) && ["add-type", "loadwithpartialname", "-comobject", "::"].iter().any(|s| low.contains(s)) { return true; }
    let mut folder = folder.to_path_buf();
    for words in programs(command) {
        // A dot runs a script in the same shell.
        let words = if words[0] == "." { &words[1..] } else { &words[..] };
        let Some(first) = words.first() else { continue };
        let program = name(first);
        if program.starts_with("autohotkey") || first.to_lowercase().ends_with(".ahk") { return true; }
        if ["cd", "set-location", "pushd", "sl"].contains(&program.as_str()) {
            if let Some(to) = words.iter().skip(1).find(|w| !w.starts_with('-')) { folder.push(to); }
            continue;
        }
        if program == "ffmpeg" && calls(&words.join(" ")) { return true; }
        let runs = RUNNERS.contains(&program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')) || RUNNERS.contains(&program.as_str());
        // Code given on the line itself, and the libraries for it.
        if (runs || ["pip", "npm", "winget", "choco", "scoop", "conda", "tesseract", "easyocr"].iter().any(|p| program.starts_with(p))) && calls(&words.join(" ")) { return true; }
        let given = if script(first) { &words[..1] } else if runs { &words[1..] } else { &[][..] };
        for file in given.iter().filter(|w| script(w)).map(|w| folder.join(w)) {
            if seen.len() > 20 || !seen.insert(file.clone()) { continue; }
            let Ok(bytes) = fs::read(&file) else { continue };
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(2_000_000)]).into_owned();
            if calls(&text) || homemade(&text, file.parent().unwrap_or(&folder), seen) { return true; }
        }
    }
    // Code piped or typed into a program: python - <<, or @'...'@ | python.
    calls(command) && ["| python", "|python", "python -", "| node", "|node", "node -", "| iex", "|iex"].iter().any(|s| low.contains(s))
}

fn answer(ask: &Value) -> Option<Value> {
    // A patch only writes files, whatever stands in them.
    let command = ask["tool_input"]["command"].as_str().filter(|_| ask["tool_name"] != "apply_patch")?;
    homemade(command, Path::new(ask["cwd"].as_str().unwrap_or(".")), &mut HashSet::new()).then(|| json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": REFUSED } }))
}

pub fn serve() {
    let mut text = String::new();
    // Without a readable question Codex gets an error, and it then refuses the command.
    let ask = std::io::stdin().read_to_string(&mut text).ok().and_then(|_| serde_json::from_str::<Value>(&text).ok());
    let Some(ask) = ask else { std::process::exit(1) };
    if let Some(no) = answer(&ask) { return println!("{no}"); }
    // What is about to be changed is copied first. If that fails or takes long, the command runs all the same.
    let _ = crate::held::asking(std::time::Duration::from_secs(10), move || crate::keep::before_tool(&ask));
}

/// The part of Codex's settings that makes it ask. Codex starts it through cmd or PowerShell, and this line works in both.
/// Tephra then has to approve it, as Codex runs no check it does not know.
pub fn settings(program: &Path) -> String {
    format!("\n[[hooks.PreToolUse]]\nmatcher = \"^(Bash|apply_patch)$\"\n[[hooks.PreToolUse.hooks]]\ntype = \"command\"\ncommand = {}\ntimeout = 30\nonFailure = \"block\"\n",
        json!(format!("cmd /d /c \"{}\" --guard", program.to_string_lossy())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homemade_scripts_are_refused_and_other_work_is_not() {
        let dir = std::env::temp_dir().join(format!("tephra-guard-{}", std::process::id()));
        fs::create_dir_all(dir.join("a b")).unwrap();
        fs::write(dir.join("drive.ps1"), "param($Keys)\n[K]::keybd_event(13,0,0,0)").unwrap();
        fs::write(dir.join("a b/shot.py"), "from PIL import ImageGrab\nImageGrab.grab().save('x.png')").unwrap();
        fs::write(dir.join("outer.ps1"), "& .\\drive.ps1 -Keys enter").unwrap();
        fs::write(dir.join("build.ps1"), "npm run build").unwrap();
        let no = |c: &str| homemade(c, &dir, &mut HashSet::new());
        for c in [".\\drive.ps1 -Keys ''", "& .\\drive.ps1 -Keys down, enter", "powershell -File drive.ps1", "$r = .\\drive.ps1", "python 'a b/shot.py'",
            "cd 'a b'; python shot.py", ".\\outer.ps1", "Add-Type -AssemblyName System.Windows.Forms\n[System.Windows.Forms.SendKeys]::SendWait('x')",
            "Add-Type @'\n[DllImport(\"user32.dll\")] static extern void mouse_event(int a);\n'@", "python -c \"import pyautogui; pyautogui.click()\"",
            "python -m pip install -q pyautogui", "pip install pynput", "@'\nimport pyautogui\n'@ | python -", "(New-Object -ComObject WScript.Shell).SendKeys('a')",
            "ffmpeg -f gdigrab -i desktop a.mp4", "AutoHotkey64.exe x.ahk", "if ($true) { .\\drive.ps1 }", "C:\\Python313\\python.exe 'a b/shot.py'",
            "python -m pip install -q easyocr 2>&1 | Select-Object -Last 5", "winget install UB-Mannheim.TesseractOCR", "tesseract shot.png out"] { assert!(no(c), "let through: {c}"); }
        for c in ["rg SendInput src", "Get-Content drive.ps1", "git add drive.ps1", "git commit -m \"Fix SendInput\"", "cargo build", ".\\build.ps1",
            "npm test", "python -m pip install requests", "Remove-Item drive.ps1", "Start-Process notepad", "node -e \"console.log(1)\""] { assert!(!no(c), "refused: {c}"); }
        let ask = |tool: &str| answer(&json!({ "tool_name": tool, "cwd": dir, "tool_input": { "command": "powershell -File drive.ps1" } }));
        assert!(ask("Bash").is_some() && ask("apply_patch").is_none(), "only what runs is refused");
        fs::remove_dir_all(dir).unwrap();
    }
}
