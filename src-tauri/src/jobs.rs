//! The list of a long job. Codex tells it as `turn/plan/updated` and keeps it nowhere (`rollout/src/policy.rs` of 0.180.0), and a
//! summary of the chat keeps no calls. So Tephra puts it below the summary, and writes it to the disk for the time after a crash.
//!
//! `jobs/<chat>.json` holds `{"job": name of the job, "plan": [{"step", "status"}]}` and is there only while something is left to do.
use serde_json::{json, Map, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// The list of each session, as it stands.
static LISTS: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());
/// What was put below each summary. It stays the same in every later request, or Basalt would have to read all that follows again.
static BELOW: Mutex<BTreeMap<(String, u64), String>> = Mutex::new(BTreeMap::new());

const HEAD: &str = "[The list of the job as it stood after this summary. What is completed is not done again. What is in progress may be half done or done already: look before you do it. \
Keep the list up to date with tools.update_plan.";

fn is_open(plan: &Value) -> bool { plan.as_array().is_some_and(|p| p.iter().any(|s| s["status"] != "completed")) }

/// Takes note of a list in what Codex reports.
pub fn note(line: &str) {
    if !line.contains("\"turn/plan/updated\"") { return; }
    let Ok(told) = serde_json::from_str::<Value>(line) else { return };
    if told["method"] != "turn/plan/updated" { return; }
    if let Some(session) = told["params"]["threadId"].as_str() { LISTS.lock().unwrap().insert(session.into(), told["params"]["plan"].clone()); }
}

fn words(plan: &Value) -> String {
    if !is_open(plan) { return String::new(); }
    let lines = plan.as_array().into_iter().flatten().map(|s| format!("\n[{}] {}", match s["status"].as_str() { Some("completed") => "completed", Some("inProgress") => "in_progress", _ => "pending" }, s["step"].as_str().unwrap_or_default()));
    format!("{HEAD}{}]", lines.collect::<String>())
}

/// Puts the list below the last summary of a request. True if the request was changed.
pub fn keep_list(request: &mut Value) -> bool {
    let Some(session) = request["prompt_cache_key"].as_str().map(String::from) else { return false };
    let said = |i: &Value| i["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<String>();
    let Some(items) = request["input"].as_array_mut() else { return false };
    let Some((item, summary)) = items.iter_mut().rev().filter(|i| i["type"] == "message" && i["role"] == "user").map(|i| { let s = said(&*i); (i, s) }).find(|(_, s)| s.trim_start().starts_with(crate::relay::SUMMARY)) else { return false };
    let mut hash = DefaultHasher::new();
    summary.hash(&mut hash);
    let list = BELOW.lock().unwrap().entry((session.clone(), hash.finish())).or_insert_with(|| LISTS.lock().unwrap().get(&session).map(words).unwrap_or_default()).clone();
    if list.is_empty() { return false; }
    if let Some(parts) = item["content"].as_array_mut() { parts.push(json!({"type": "input_text", "text": list})); }
    true
}

/// How many points a message counts up, as 1: 2: 3: or line by line.
fn points(text: &str) -> usize {
    let mut next = 1;
    for w in text.split_whitespace() {
        let digits: String = w.chars().take_while(char::is_ascii_digit).collect();
        if digits.parse() == Ok(next) && matches!(&w[digits.len()..], ":" | "." | ")") { next += 1; }
    }
    let lines = text.lines().filter(|l| { let l = l.trim_start(); l.starts_with("- ") || l.starts_with("* ") || l.starts_with("\u{2022} ") }).count();
    (next - 1).max(lines)
}
/// Asks for the list below each message that counts up four points or more, as a model left it out in two of seven such jobs, and then nothing
/// can be taken up after a break. It follows from the message alone, so it is the same in every later request. True if the request was changed.
pub fn ask_list(request: &mut Value) -> bool {
    let mut changed = false;
    for i in request["input"].as_array_mut().into_iter().flatten().filter(|i| i["type"] == "message" && i["role"] == "user") {
        let said = i["content"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<String>();
        let n = points(&said);
        if n < 4 || said.trim_start().starts_with(crate::relay::SUMMARY) { continue; }
        if let Some(parts) = i["content"].as_array_mut() {
            parts.push(json!({"type": "input_text", "text": format!("[These are {n} points. Before anything else call tools.update_plan with one point for each, and tick each off once it is done.]")}));
            changed = true;
        }
    }
    changed
}

fn forget(session: &str) {
    LISTS.lock().unwrap().remove(session);
    BELOW.lock().unwrap().retain(|(s, _), _| s != session);
}

fn folder(app: &AppHandle) -> Result<PathBuf, String> { Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("jobs")) }
fn named(id: &str) -> bool { !id.is_empty() && id.len() < 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') }

/// A file that is there is complete, also after the power went.
fn put(folder: &Path, id: &str, job: &str, plan: &Value) -> std::io::Result<()> {
    let file = folder.join(id).with_extension("json");
    if !is_open(plan) { return match fs::remove_file(file) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }; }
    fs::create_dir_all(folder)?;
    let part = file.with_extension("part");
    let mut f = fs::File::create(&part)?;
    f.write_all(json!({ "job": job, "plan": plan }).to_string().as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(part, file)
}
fn read(folder: &Path) -> Map<String, Value> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "json")).filter_map(|f| {
        let kept: Value = serde_json::from_slice(&fs::read(&f).ok()?).ok()?;
        is_open(&kept["plan"]).then_some((f.file_stem()?.to_str()?.to_string(), kept))
    }).collect()
}

/// Keeps the list of a chat. One without anything left to do is forgotten. Not async, so that an older list never comes last.
#[tauri::command]
pub fn job_keep(app: AppHandle, id: String, job: String, plan: Value) -> Result<(), String> {
    if !named(&id) { return Err("That is no chat.".into()); }
    // The user dropped it, so the model hears no more of it. Every other list is known from `note` already.
    if plan.as_array().is_none_or(|p| p.is_empty()) { forget(&id); }
    put(&folder(&app)?, &id, &job, &plan).map_err(|e| format!("The list of the job could not be saved: {e}"))
}

/// The unfinished lists of all chats.
#[tauri::command(async)]
pub fn job_lists(app: AppHandle) -> Result<Map<String, Value>, String> {
    let kept = read(&folder(&app)?);
    let mut lists = LISTS.lock().unwrap();
    for (id, k) in &kept { lists.entry(id.clone()).or_insert_with(|| k["plan"].clone()); }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(states: &[&str]) -> Value { states.iter().enumerate().map(|(n, s)| json!({"step": format!("Point {n}"), "status": s})).collect() }
    fn told(session: &str, plan: &Value) { note(&json!({"method": "turn/plan/updated", "params": {"threadId": session, "turnId": "t", "explanation": null, "plan": plan}}).to_string()); }
    fn said(role: &str, text: &str) -> Value { json!({"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]}) }
    fn request(session: &str, summary: &str, more: &[Value]) -> Value {
        let items: Vec<Value> = [said("user", "Do ten things"), said("user", &format!("{} of its thinking process. {summary}", crate::relay::SUMMARY))].into_iter().chain(more.iter().cloned()).collect();
        json!({"prompt_cache_key": session, "input": items})
    }

    #[test]
    fn a_message_with_four_points_asks_for_the_list() {
        assert_eq!(points("Ten things. 1: send Tom \"a\". 2: send b. 3: write c. 4: close it."), 4);
        assert_eq!((points("- a\n- b\n- c\n- d"), points("At 4: 30 meet me, 2. floor"), points("1. a 2. b 3. c")), (4, 0, 3));
        let user = |t: &str| json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": t}]});
        let mut r = json!({"input": [user("1. a 2. b 3. c 4. d"), user("Thanks!")]});
        assert!(ask_list(&mut r));
        assert_eq!((r["input"][0]["content"].as_array().unwrap().len(), r["input"][1]["content"].as_array().unwrap().len()), (2, 1));
        assert!(r["input"][0]["content"][1]["text"].as_str().unwrap().starts_with("[These are 4 points."));
        assert!(!ask_list(&mut json!({"input": [user("Open my mail.")]})));
    }
    #[test]
    fn the_list_outlives_a_summary_and_the_prompt_stays_the_same() {
        told("j1", &plan(&["completed", "inProgress", "pending"]));
        let mut before = json!({"prompt_cache_key": "j1", "input": [said("user", "Do ten things")]});
        assert!(!keep_list(&mut before), "without a summary the model still has its own calls");
        let mut first = request("j1", "Half way.", &[]);
        assert!(keep_list(&mut first));
        let list = first["input"][1]["content"][1]["text"].as_str().unwrap().to_string();
        assert!(list.starts_with(HEAD) && list.ends_with("\n[completed] Point 0\n[in_progress] Point 1\n[pending] Point 2]"));
        // Later the list has moved on, which the model knows from its own calls. The start of the prompt must not change.
        told("j1", &plan(&["completed", "completed", "inProgress"]));
        let mut later = request("j1", "Half way.", &[said("assistant", "Point 1 is done.")]);
        assert!(keep_list(&mut later));
        assert_eq!((&later["input"][0], &later["input"][1]), (&first["input"][0], &first["input"][1]));
        // The next summary brings the newer one.
        let mut next = request("j1", "Nearly there.", &[]);
        assert!(keep_list(&mut next) && next["input"][1]["content"][1]["text"].as_str().unwrap().contains("[completed] Point 1"));
        // Dropped by the user, it is gone from there too.
        forget("j1");
        assert!(!keep_list(&mut request("j1", "Nearly there.", &[])));
    }

    #[test]
    fn a_finished_list_and_that_of_another_chat_are_left_out() {
        told("j2", &plan(&["completed", "completed"]));
        for session in ["j2", "j3"] { assert!(!keep_list(&mut request(session, "All done.", &[])), "{session}"); }
        // A list made after a summary does not come below that one.
        told("j3", &plan(&["pending"]));
        assert!(!keep_list(&mut request("j3", "All done.", &[])));
    }

    #[test]
    fn an_unfinished_list_is_there_after_a_crash() {
        let folder = std::env::temp_dir().join(format!("tephra-jobs-{}", std::process::id()));
        let half = plan(&["completed", "inProgress"]);
        put(&folder, "a-1", "turn-1", &plan(&["inProgress", "pending"])).unwrap();
        put(&folder, "a-1", "turn-1", &half).unwrap();
        put(&folder, "a-2", "turn-2", &half).unwrap();
        // What a crash in the middle of writing leaves behind is not read.
        fs::write(folder.join("a-3.part"), "{\"job\":").unwrap();
        fs::write(folder.join("a-4.json"), "{\"job\":").unwrap();
        put(&folder, "a-2", "turn-2", &plan(&["completed", "completed"])).unwrap();
        put(&folder, "a-5", "", &json!([])).unwrap();
        assert_eq!(Value::Object(read(&folder)), json!({"a-1": {"job": "turn-1", "plan": half}}));
        let _ = fs::remove_dir_all(&folder);
        assert!(named("01a2ca76-05e8") && !named("../x") && !named(""));
    }
}
