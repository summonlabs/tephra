//! Everything Tephra asks Basalt directly. Prompts go through Codex, never through here.

use serde_json::Value;
use std::sync::RwLock;
use std::time::Duration;

static ADDRESS: RwLock<String> = RwLock::new(String::new());

/// Where Basalt answers: this PC, unless Settings names another address.
pub fn base() -> String {
    let set = ADDRESS.read().unwrap();
    if set.is_empty() { "http://127.0.0.1:8080".into() } else { set.clone() }
}

#[tauri::command]
pub fn basalt_address(url: String) -> Result<(), String> {
    let url = url.trim().trim_end_matches('/').trim_end_matches("/v1").to_string();
    let plain = url.split_once("://").is_some_and(|(s, host)| s == "http" && !host.is_empty());
    if !(url.is_empty() || plain) || url.contains(['"', '\\', ' ', '\n']) {
        return Err("The address must look like http://127.0.0.1:8080.".into());
    }
    *ADDRESS.write().unwrap() = url;
    Ok(())
}

fn get(path: &str) -> Result<Value, String> {
    let base = base();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .into();
    let text = agent
        .get(format!("{base}{path}"))
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("Basalt is not answering at {base}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("Basalt sent an unreadable reply: {e}"))
}

/// What each slot is doing now, including how much of a prompt has been read.
#[tauri::command(async)]
pub fn basalt_slots() -> Result<Value, String> {
    get("/slots")
}

#[tauri::command(async)]
pub fn basalt_models() -> Result<Value, String> {
    get("/v1/models")
}

#[tauri::command(async)]
pub fn basalt_metrics() -> Result<Value, String> {
    get("/metrics")
}
