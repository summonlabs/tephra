//! The only module that knows about Codex: finding it, configuring it for Basalt and passing
//! its app-server messages (one JSON object per line) to and from the window.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

/// Running engines by name: "main" for the user's work, "trial" while a new version is tested.
#[derive(Default)]
pub struct Engine(Mutex<HashMap<String, Running>>);

struct Running {
    child: Child,
    stdin: ChildStdin,
}

impl Engine {
    pub fn stop(&self, name: &str) {
        if let Some(mut r) = self.0.lock().unwrap().remove(name) {
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }
}

// Only what a model cannot know by itself. How to work is left to the model.
const INSTRUCTIONS: &str = "You are a coding agent in Tephra, working with the user on their PC.";
const TOOL_NOTES: &str = " In exec scripts only what is passed to text(...) or image(...) comes back, pictures through image(...).";
const WINDOWS_NOTES: &str = " Commands run in Windows PowerShell 5.1, where && and || are errors, and where 2>&1 or 2>$null on a \
program such as git or npm gives exit code 1 for any warning.";
const NO_SCREEN: &str = " You cannot see or use the user's screen here. The user can turn on Use this PC with Ctrl+U.";
/// The tools are there whether the switch is on or off, so it works in the middle of a piece of work.
const SCREEN: &str = " Only the mcp__computer tools see and use the user's screen, whatever earlier messages say. They work while Use this PC \
is on. The user can switch it at any moment with Ctrl+U; while it is off the tools answer that. \
You run in the window titled Tephra, and its Stop button or Esc twice ends your work. When the user asks where something is or how it is done, show it with point_out. \
In programs with buttons and fields use_control is surer and quicker than clicks. \
Every call takes the user's time, so put what you already know to come next into one call of steps, above all the save after a change. Do alone only what you have to look at before you can go on. Before you say that something is done, compare the last picture with every part of what the user asked for, and after saving or sending look whether it really happened. When something you do comes back to the same state twice, that way is wrong: stop, say in one sentence what is in the way, and take another. \
When the user wishes for something while you work, do it at the first place where it can be done, for example in a menu you are just passing, \
and before anything you planned yourself. \
The user mostly speaks, and a program writes it down. A word that makes no sense was misheard, above all a name: take what sounds alike and fits what is on the screen, \
and ask only if it matters and you cannot tell. What they say later does not cancel it unless it speaks against it. If it has to wait, say so in a few words. \
Close programs cleanly with their Close button or Alt+F4 instead of force-killing their process, which triggers crash-recovery prompts on reopen. For long or formatted documents and spreadsheets, write or edit the file on disk and open it instead of typing whole pages keystroke by keystroke.";

/// The user talks to the model and to Tephra through the same microphone.
const OWN: &str = " With the mcp__tephra tools you start, open and name the user's chats in Tephra, change some of its settings, and undo what you did to their files, when they ask for that. What they want done at a certain time, or again and again, becomes a scheduled task there.";

/// Codex offers its list only if the settings say so (`resolve_update_plan_enabled`), and without these words a model has no reason to use it.
const LIST: &str = " For work of four or more separate points, keep a list with tools.update_plan: one point for each thing the user will find done, in their words. \
Mark a point completed once you have seen that it is done, in the same script as the first action of the next point, and go on by yourself until all are done or you need the user. \
When work was cut off, look how things stand before you repeat a point, above all one that sends, buys or deletes something.";

fn instructions(screen: bool, own: bool) -> String {
    [INSTRUCTIONS, TOOL_NOTES, if cfg!(windows) { WINDOWS_NOTES } else { "" }, if screen { SCREEN } else { NO_SCREEN }, if own { OWN } else { "" }, LIST].concat()
}

/// The user's own Codex. The native program inside an npm install starts faster than its Node wrapper.
pub fn installed_codex() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "codex.exe" } else { "codex" };
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let scope = Path::new(&appdata).join("npm/node_modules/@openai");
        for base in [scope.join("codex/node_modules/@openai"), scope] {
            for (pkg, triple) in [
                ("codex-win32-x64", "x86_64-pc-windows-msvc"),
                ("codex-win32-arm64", "aarch64-pc-windows-msvc"),
            ] {
                let p = base.join(pkg).join("vendor").join(triple).join("bin").join(exe);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file()))
}

/// Codex without a console window, and without the folder of Store aliases such as pwsh.exe: its sandbox is
/// sometimes refused access to those, so it uses the PowerShell that ships with Windows.
pub fn command(codex: &Path) -> Command {
    let mut cmd = Command::new(codex);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
        if let Some(path) = std::env::var_os("PATH") {
            let dirs = std::env::split_paths(&path)
                .filter(|d| !d.to_string_lossy().to_lowercase().contains("\\windowsapps"));
            if let Ok(clean) = std::env::join_paths(dirs) {
                cmd.env("PATH", clean);
            }
        }
    }
    cmd
}

fn catalog_entry(model: &Value, priority: usize, screen: bool, own: bool) -> Option<Value> {
    let id = model["id"].as_str()?;
    let context = model["context_length"].as_u64().unwrap_or(131_072);
    let efforts: Vec<&str> = model["reasoning"]["supported_efforts"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).filter(|e| *e != "none").collect())
        .unwrap_or_default();
    let default = model["reasoning"]["default_effort"].as_str().unwrap_or("high");
    // Codex rejects the whole catalog if it meets an input type it does not know, such as video.
    let images = model["architecture"]["input_modalities"]
        .as_array()
        .is_some_and(|a| a.iter().any(|m| m == "image"));
    let modalities = if images { json!(["text", "image"]) } else { json!(["text"]) };
    Some(json!({
        "slug": id,
        "display_name": id,
        "description": "Served by Basalt.",
        "default_reasoning_level": default,
        "supported_reasoning_levels": efforts.iter().map(|e| json!({"effort": e, "description": e})).collect::<Vec<_>>(),
        "shell_type": "unified_exec",
        "visibility": "list",
        "supported_in_api": true,
        "priority": priority,
        "additional_speed_tiers": [],
        "service_tiers": [],
        "available_access_programs": {"cyber": ["standard"]},
        "availability_nux": null,
        "upgrade": null,
        "model_messages": null,
        "include_skills_usage_instructions": false,
        "include_plugin_usage_instructions": false,
        "include_apps_usage_instructions": false,
        "default_reasoning_summary": "none",
        "support_verbosity": false,
        "default_verbosity": "low",
        "apply_patch_tool_type": "freeform",
        "web_search_tool_type": "text",
        "truncation_policy": {"mode": "tokens", "limit": 10000},
        "supports_image_detail_original": false,
        "context_window": context,
        "max_context_window": context,
        "effective_context_window_percent": 95,
        "experimental_supported_tools": [],
        "input_modalities": modalities,
        "supports_search_tool": false,
        "supports_experimental_context": false,
        "use_responses_lite": false,
        "supports_reasoning_effort_updates": true,
        "tool_mode": "code_mode_only",
        "multi_agent_version": "v2",
        "base_instructions": instructions(screen, own)
    }))
}

/// Tephra keeps its own Codex home, so the user's Codex settings are never touched.
fn write_home(home: &Path, models: &Value, model: &str, compact: Option<u64>, computer: Option<&Path>, own: Option<&Path>) -> Result<(), String> {
    let entries: Vec<Value> = models["data"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, m)| catalog_entry(m, i, computer.is_some(), own.is_some()))
        .collect();
    let first = entries
        .iter()
        .find(|e| e["slug"] == model)
        .ok_or("Basalt has no model loaded")?;
    let catalog = home.join("catalog.json");
    let config = format!(
        r#"model = {model}
model_provider = "basalt"
model_catalog_json = {catalog}
model_reasoning_effort = {effort}
approval_policy = "on-request"
sandbox_mode = "workspace-write"
{compact}
[model_providers.basalt]
name = "Basalt"
base_url = "{base}/v1"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false

[features]
apps = false
plugins = false
remote_plugin = false
plugin_sharing = false
tool_suggest = false
image_generation = false
browser_use = false
browser_use_external = false
browser_use_full_cdp_access = false
in_app_browser = false
computer_use = false
memories = false

[tools.update_plan]
enabled = true

[windows]
sandbox = "unelevated"
{computer}{own}{guard}"#,
        base = crate::relay::address(),
        compact = compact.map(|n| format!("model_auto_compact_token_limit = {n}\n")).unwrap_or_default(),
        // Looking needs no answer from the user; everything else asks in the way the window decides.
        computer = computer.zip(std::env::current_exe().ok()).map(|(folder, exe)| format!(
            "\n[mcp_servers.computer]\ncommand = {}\nargs = [\"--computer\", {}]\nstartup_timeout_sec = 20\ntool_timeout_sec = 150\ndefault_tools_approval_mode = \"writes\"\n",
            json!(exe.to_string_lossy()), json!(folder.to_string_lossy()))).unwrap_or_default(),
        // The user asked for it in so many words, and can undo each of these in the window.
        own = own.zip(std::env::current_exe().ok()).map(|(folder, exe)| format!(
            "\n[mcp_servers.tephra]\ncommand = {}\nargs = [\"--own\", {}]\nstartup_timeout_sec = 20\ntool_timeout_sec = 30\ndefault_tools_approval_mode = \"approve\"\n",
            json!(exe.to_string_lossy()), json!(folder.to_string_lossy()))).unwrap_or_default(),
        guard = std::env::current_exe().map(|exe| crate::guard::settings(&exe)).unwrap_or_default(),
        model = first["slug"],
        effort = first["default_reasoning_level"],
        catalog = json!(catalog.to_string_lossy()),
    );
    fs::create_dir_all(home)
        .and_then(|_| fs::write(&catalog, json!({ "models": entries }).to_string()))
        .and_then(|_| fs::write(home.join("config.toml"), config))
        .map_err(|e| format!("could not write Tephra's settings: {e}"))
}

/// Leaves out the pictures that tools gave the model. The window never shows them, and in a long chat they are nearly all
/// of what Codex sends when it is opened. Pictures the user attached are written another way and stay.
fn slim(line: String) -> String {
    const LEAST: usize = 1000;
    let b = line.as_bytes();
    if b.len() < LEAST { return line; }
    let mut out = String::new();
    let (mut kept, mut from) = (0, 0);
    while let Some(n) = line[from..].find("\"data") {
        let name = from + n + 5;
        // The controller's answer is a text inside the message, where every quote has a backslash.
        let Some(start) = ["\":\"", "\\\":\\\""].iter().find(|q| b[name..].starts_with(q.as_bytes())).map(|q| name + q.len()) else { from = name; continue };
        let end = b[start..].iter().position(|c| matches!(c, b'"' | b'\\')).map_or(b.len(), |n| start + n);
        if end - start >= LEAST && b[start..start + LEAST].iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=')) {
            out.push_str(&line[kept..start]);
            kept = end;
        }
        from = end;
    }
    if kept == 0 { return line; }
    out.push_str(&line[kept..]);
    out
}

#[tauri::command(async)]
pub fn engine_start(app: AppHandle, engine: State<Engine>, name: String, version: Option<String>, models: Value, model: String, compact: Option<u64>, computer: bool, events: Channel<String>) -> Result<(), String> {
    engine.stop(&name);
    let codex = crate::engines::find(&app, version.as_deref())?;
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let (home, log) = if name == "main" { ("codex", "engine.log") } else { ("codex-trial", "trial.log") };
    let home = data.join(home);
    let computer = if computer && name == "main" { Some(crate::computer::folder(&app)?).filter(|f| f.is_dir()) } else { None };
    let own = if name == "main" { Some(crate::own::folder(&app)?) } else { None };
    write_home(&home, &models, &model, compact, computer.as_deref(), own.as_deref())?;
    if name == "main" {
        let context = models["data"].as_array().into_iter().flatten().find(|m| m["id"] == model.as_str()).and_then(|m| m["context_length"].as_u64()).unwrap_or(131_072);
        crate::relay::set_room(compact.unwrap_or(context * 9 / 10) as usize);
    }
    if name == "main" { if let Some(kept) = crate::keep::Store::own() { kept.mend(); } }
    if let Some(folder) = &computer {
        crate::computer::forget_answers(folder);
        crate::veil::mend(folder);
        crate::clip::allow(folder, models["data"].as_array().and_then(|a| a.iter().find(|m| m["id"] == model.as_str())));
    }
    let log = fs::File::create(data.join(log)).map_err(|e| e.to_string())?;
    let mut cmd = command(&codex);
    cmd.arg("app-server")
        .env("CODEX_HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(log);
    let mut child = cmd.spawn().map_err(|e| format!("Codex could not start: {e}"))?;
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let main = name == "main";
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            crate::early::used(&line);
            crate::jobs::note(&line);
            if main { crate::keep::note(&line, &events); }
            if let Some(folder) = &computer { crate::relay::note(&line, folder); }
            if events.send(slim(line)).is_err() {
                return;
            }
        }
        let _ = events.send(r#"{"method":"tephra/engineStopped"}"#.into());
    });
    engine.0.lock().unwrap().insert(name, Running { child, stdin });
    Ok(())
}

#[tauri::command]
pub fn engine_send(engine: State<Engine>, name: String, message: String) -> Result<(), String> {
    let mut guard = engine.0.lock().unwrap();
    let running = guard.get_mut(&name).ok_or("the engine is not running")?;
    running
        .stdin
        .write_all(format!("{message}\n").as_bytes())
        .and_then(|_| running.stdin.flush())
        .map_err(|e| format!("Codex stopped: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `engine_start` sets up, for a play test without the window: Codex' home, and the relay with a real Basalt behind it.
    /// Every line of its input is a report of Codex, as in `engine_start`. TRIAL_EXE is the Tephra whose tools are tried.
    #[test]
    #[ignore = "needs a Basalt with a model"]
    fn a_session_for_a_trial() {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is missing"));
        crate::basalt::basalt_address(env("BASALT")).unwrap();
        let (home, tools, compact) = (PathBuf::from(env("TRIAL_HOME")), PathBuf::from(env("TRIAL_TOOLS")), std::env::var("TRIAL_COMPACT").ok().and_then(|n| n.parse().ok()));
        let models = crate::basalt::basalt_models().unwrap();
        let model = models["data"].as_array().unwrap().iter().find(|m| m["status"]["value"] == "loaded").unwrap_or(&models["data"][0]).clone();
        let id = model["id"].as_str().unwrap();
        write_home(&home, &models, id, compact, Some(&tools), None).unwrap();
        let (file, me) = (home.join("config.toml"), std::env::current_exe().unwrap());
        let config = fs::read_to_string(&file).unwrap().replace(&json!(me.to_string_lossy()).to_string(), &json!(env("TRIAL_EXE")).to_string());
        fs::write(&file, config).unwrap();
        crate::relay::set_room(compact.unwrap_or(model["context_length"].as_u64().unwrap_or(131_072) * 9 / 10) as usize);
        crate::clip::allow(&tools, Some(&model));
        eprintln!("READY {id}");
        for line in std::io::stdin().lines().map_while(Result::ok) {
            crate::early::used(&line);
            crate::jobs::note(&line);
            crate::relay::note(&line, &tools);
        }
    }

    #[test]
    fn only_pictures_from_tools_are_left_out() {
        let picture = "/9j/".repeat(400);
        let plain = |d: &str| serde_json::json!({ "result": { "content": [{ "type": "image", "data": d, "mimeType": "image/jpeg" }, { "type": "text", "text": "Screen é" }] } }).to_string();
        let inside = |d: &str| serde_json::json!({ "content": [{ "type": "text", "text": plain(d) }] }).to_string();
        assert_eq!(slim(plain(&picture)), plain(""));
        // One that Codex cut short has words in the middle.
        assert_eq!(slim(inside(&format!("{picture}…9000 tokens truncated…{picture}"))), inside(""));
        for keep in [
            serde_json::json!({ "content": [{ "type": "image", "url": format!("data:image/png;base64,{picture}") }] }).to_string(),
            serde_json::json!({ "data": "word ".repeat(600), "text": format!("\"data\": {picture}") }).to_string(),
            plain("abcd"),
        ] { assert_eq!(slim(keep.clone()), keep); }
    }

    /// Leaves the folder in place, so that a real Codex can be started on it.
    #[test]
    fn the_screen_is_offered_only_when_asked() {
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-home");
        let models = json!({ "data": [{ "id": "m", "architecture": { "input_modalities": ["text", "image"] }, "reasoning": { "supported_efforts": ["low"], "default_effort": "low" } }] });
        write_home(&home, &models, "m", None, None, None).unwrap();
        let config = fs::read_to_string(home.join("config.toml")).unwrap();
        assert!(!config.contains("mcp_servers") && config.contains("\n[tools.update_plan]\nenabled = true\n"));
        let told = || fs::read_to_string(home.join("catalog.json")).unwrap().contains("You cannot see or use the user's screen here");
        assert!(told());
        write_home(&home, &models, "m", Some(50_000), Some(Path::new("C:\\a b\\c")), Some(Path::new("C:\\o"))).unwrap();
        assert!(!told());
        let config = fs::read_to_string(home.join("config.toml")).unwrap();
        assert!(config.contains("\n[mcp_servers.tephra]\n") && config.contains(r#"args = ["--own", "C:\\o"]"#));
        assert!(config.contains("\n[mcp_servers.computer]\n") && config.contains(r#"args = ["--computer", "C:\\a b\\c"]"#) && config.contains("\ndefault_tools_approval_mode = \"writes\"\n"));
    }
}
