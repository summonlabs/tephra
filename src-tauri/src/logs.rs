//! Reads the session logs Codex writes, to show what a session's context is made of. Totals come from Codex;
//! the split between kinds is estimated from the length of each part and scaled to match them.

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// The kinds, in the order the window draws them. "tools" is what the log leaves out: the tool descriptions.
const KINDS: [&str; 7] = ["system", "tools", "context", "user", "reply", "reasoning", "output"];
const TOOLS: usize = 1;

#[derive(Serialize, Clone)]
struct Part {
    /// Line of the log, and for a compacted history the place within it.
    line: usize,
    sub: Option<usize>,
    kind: usize,
    tokens: f64,
    title: String,
    /// The first request that carried this part, and the one it was gone from.
    from: usize,
    until: Option<usize>,
}

#[derive(Serialize)]
struct Request {
    time: String,
    input: u64,
    cached: u64,
    output: u64,
    reasoning: u64,
    mix: [f64; 7],
    model_s: f64,
    command_s: f64,
    compacted: bool,
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

fn all(app: &AppHandle) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    files(&app.path().app_data_dir().map_err(|e| e.to_string())?.join("codex").join("sessions"), &mut out);
    Ok(out)
}

fn log_of(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    let end = format!("{id}.jsonl");
    all(app)?.into_iter().find(|p| p.to_string_lossy().ends_with(&end)).ok_or_else(|| "This session has no log yet.".into())
}

/// Every piece of text in a message, call or result. Pictures count as nothing here.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(text_of).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n"),
        Value::Object(o) => ["text", "input", "arguments", "output", "content", "summary", "message"]
            .iter()
            .filter_map(|k| o.get(*k))
            .map(text_of)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn kind_of(p: &Value, text: &str) -> Option<usize> {
    Some(match (p["type"].as_str()?, p["role"].as_str()) {
        ("message", Some("assistant")) => 4,
        ("message", Some("user")) if !text.trim_start().starts_with('<') && !text.starts_with("# AGENTS.md") => 3,
        ("message", _) => 2,
        ("reasoning", _) => 5,
        (t, _) if t.ends_with("_output") => 6,
        (t, _) if t.ends_with("_call") => 4,
        ("compaction" | "compaction_summary" | "context_compaction", _) => 2,
        _ => return None,
    })
}

/// Close to what the models Basalt serves make of code and English.
fn tokens(text: &str) -> f64 {
    text.chars().count() as f64 / 3.8
}

fn title(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("Script completed") && !l.starts_with("Wall time") && *l != "Output:")
        .unwrap_or("").chars().take(140).collect()
}

fn part(p: &Value, line: usize, sub: Option<usize>, from: usize) -> Option<Part> {
    let text = text_of(p);
    let kind = kind_of(p, &text)?;
    Some(Part { line, sub, kind, tokens: tokens(&text), title: title(&text), from, until: None })
}

/// Seconds since midnight UTC on day 0; enough to subtract one log time from another.
fn seconds(t: &str) -> Option<f64> {
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<f64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (y, m) = if m <= 2.0 { (y - 1.0, m + 12.0) } else { (y, m) };
    let days = (365.25 * y).floor() - (y / 100.0).floor() + (y / 400.0).floor() + (30.6001 * (m + 1.0)).floor() + d;
    Some(days * 86400.0 + n(11, 13)? * 3600.0 + n(14, 16)? * 60.0 + t.get(17..)?.trim_end_matches('Z').parse::<f64>().ok()?)
}

fn read(path: &Path) -> Result<Value, String> {
    let file = fs::File::open(path).map_err(|e| format!("the session log could not be read: {e}"))?;
    let (mut parts, mut requests): (Vec<Part>, Vec<Request>) = (Vec::new(), Vec::new());
    let (mut tools, mut window, mut compacted) = (None::<f64>, 0, false);
    let (mut asked, mut called, mut command_s) = (None::<f64>, None::<f64>, 0.0);
    for (line, text) in BufReader::new(file).lines().map_while(Result::ok).enumerate() {
        // The largest lines are copies of what is read elsewhere; skip them unparsed.
        if text.get(..200).unwrap_or(&text).contains(r#""type":"item_completed""#) || text.contains(r#""type": "item_completed""#) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        let (p, now) = (&v["payload"], v["timestamp"].as_str().and_then(seconds));
        match v["type"].as_str().unwrap_or("") {
            "session_meta" => {
                let t = text_of(&p["base_instructions"]);
                parts.push(Part { line, sub: None, kind: 0, tokens: tokens(&t), title: title(&t), from: 0, until: None });
            }
            "event_msg" if p["type"] == "task_started" => window = p["model_context_window"].as_u64().unwrap_or(window),
            "response_item" => {
                let t = p["type"].as_str().unwrap_or("");
                if t.ends_with("_output") {
                    if let (Some(a), Some(b)) = (called.take(), now) {
                        command_s += (b - a).max(0.0);
                    }
                    asked = now;
                } else if t.ends_with("_call") {
                    called = called.or(now);
                } else if p["role"] == "user" || p["role"] == "developer" {
                    asked = now;
                }
                // What a request produced is first carried by the next one.
                let own = matches!(t, "reasoning") || t.ends_with("_call") || p["role"] == "assistant";
                parts.extend(part(p, line, None, requests.len() + usize::from(own)));
            }
            "compacted" => {
                let at = requests.len();
                for old in parts.iter_mut().filter(|x| x.kind != 0 && x.until.is_none()) {
                    old.until = Some(at);
                }
                match p["replacement_history"].as_array() {
                    Some(kept) => parts.extend(kept.iter().enumerate().filter_map(|(i, x)| part(x, line, Some(i), at))),
                    None => {
                        let t = text_of(&p["message"]);
                        parts.push(Part { line, sub: None, kind: 2, tokens: tokens(&t), title: title(&t), from: at, until: None });
                    }
                }
                compacted = true;
            }
            "token_usage_record" => {
                let n = |k: &str| p["usage"][k].as_u64().unwrap_or(0);
                let (at, input) = (requests.len(), n("input_tokens"));
                let mut mix = [0.0; 7];
                for x in parts.iter().filter(|x| x.from <= at && x.until.is_none_or(|u| u > at)) {
                    mix[x.kind] += x.tokens;
                }
                let known: f64 = mix.iter().sum();
                let tools = *tools.get_or_insert((input as f64 - known).max(0.0));
                let scale = if known > 0.0 { (input as f64 - tools).max(0.0) / known } else { 0.0 };
                mix.iter_mut().for_each(|m| *m *= scale);
                mix[TOOLS] = tools.min(input as f64);
                requests.push(Request {
                    time: v["timestamp"].as_str().unwrap_or("").into(),
                    input, cached: n("cached_input_tokens"), output: n("output_tokens"), reasoning: n("reasoning_output_tokens"), mix,
                    model_s: match (asked, now) { (Some(a), Some(b)) => (b - a).max(0.0), _ => 0.0 },
                    command_s: std::mem::take(&mut command_s),
                    compacted: std::mem::take(&mut compacted),
                });
            }
            _ => {}
        }
    }
    Ok(json!({ "kinds": KINDS, "window": window, "requests": requests, "parts": parts }))
}

#[tauri::command(async)]
pub fn session_context(app: AppHandle, id: String) -> Result<Value, String> {
    read(&log_of(&app, &id)?)
}

/// The whole text of one part, read only when someone opens it.
/// How many tokens a session held when it last ran, as Codex counted them. 0 if it never got an answer.
#[tauri::command(async)]
pub fn session_size(app: AppHandle, id: String) -> Result<u64, String> {
    let file = fs::File::open(log_of(&app, &id)?).map_err(|e| format!("the session log could not be read: {e}"))?;
    Ok(last_size(BufReader::new(file)))
}

fn last_size(log: impl BufRead) -> u64 {
    log.lines()
        .map_while(Result::ok)
        .filter(|l| l.get(..200).unwrap_or(l).contains(r#""type":"token_count""#))
        .filter_map(|l| serde_json::from_str::<Value>(&l).ok()?["payload"]["info"]["last_token_usage"]["total_tokens"].as_u64())
        .last()
        .unwrap_or(0)
}

#[tauri::command(async)]
pub fn session_part(app: AppHandle, id: String, line: usize, sub: Option<usize>) -> Result<String, String> {
    let file = fs::File::open(log_of(&app, &id)?).map_err(|e| format!("the session log could not be read: {e}"))?;
    let text = BufReader::new(file).lines().map_while(Result::ok).nth(line).ok_or("that part is no longer in the log")?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let p = &v["payload"];
    Ok(match (v["type"].as_str(), sub) {
        (Some("session_meta"), _) => text_of(&p["base_instructions"]),
        (Some("compacted"), Some(i)) => text_of(&p["replacement_history"][i]),
        (Some("compacted"), None) => text_of(&p["message"]),
        _ => text_of(p),
    })
}

/// Saves a session where the user chose: Codex's own log, or the same conversation as readable text.
#[tauri::command(async)]
pub fn session_export(app: AppHandle, id: String, title: String, path: PathBuf) -> Result<(), String> {
    let log = log_of(&app, &id)?;
    let failed = |e: std::io::Error| format!("The session could not be saved: {e}");
    if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("jsonl")) {
        return fs::copy(log, path).map(drop).map_err(failed);
    }
    fs::write(path, session_text(app, id, title)?).map_err(failed)
}

/// The conversation as readable text.
#[tauri::command(async)]
pub fn session_text(app: AppHandle, id: String, title: String) -> Result<String, String> {
    let log = log_of(&app, &id)?;
    let failed = |e: std::io::Error| format!("The session could not be read: {e}");
    let mut out = format!("# {title}\n");
    for text in BufReader::new(fs::File::open(log).map_err(failed)?).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        if v["type"] != "response_item" {
            continue;
        }
        let p = &v["payload"];
        let body = text_of(p);
        let head = match kind_of(p, &body) {
            Some(3) => "You",
            Some(4) if p["type"] == "message" => "Tephra",
            Some(4) => "Command",
            Some(5) => "Thinking",
            Some(6) => "Result",
            _ => continue,
        };
        if body.trim().is_empty() {
            continue;
        }
        let when = v["timestamp"].as_str().and_then(|t| t.get(..19)).unwrap_or("").replace('T', " ");
        out += &format!("\n## {head} ({when} UTC)\n\n");
        if matches!(head, "Command" | "Result") {
            // A fence longer than any inside the text, so code in it cannot end the block early.
            let longest = body.split(|c| c != '`').map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(longest.max(2) + 1);
            out += &format!("{fence}\n{}\n{fence}\n", body.trim_end());
        } else {
            out += &format!("{}\n", body.trim());
        }
    }
    Ok(out)
}

/// Tokens and requests per day, over every session.
#[tauri::command(async)]
pub fn all_sessions(app: AppHandle) -> Result<Value, String> {
    let (mut days, mut sessions) = (BTreeMap::<String, [u64; 4]>::new(), 0);
    for path in all(&app)? {
        let Ok(file) = fs::File::open(path) else { continue };
        let mut any = false;
        for text in BufReader::new(file).lines().map_while(Result::ok) {
            if !text.get(..160).unwrap_or(&text).contains("token_usage_record") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
            let n = |k: &str| v["payload"]["usage"][k].as_u64().unwrap_or(0);
            // The hour is kept so the window can place it in the reader's own day.
            let hour = v["timestamp"].as_str().and_then(|t| t.get(..13)).unwrap_or("").to_string();
            let day = days.entry(hour).or_default();
            for (sum, x) in day.iter_mut().zip([n("input_tokens"), n("cached_input_tokens"), n("output_tokens"), 1]) {
                *sum += x;
            }
            any = true;
        }
        sessions += u32::from(any);
    }
    Ok(json!({ "sessions": sessions, "hours": days }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compaction_and_totals() {
        let dir = std::env::temp_dir().join(format!("tephra-log-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.jsonl");
        let say = |role: &str, t: &str| json!({"timestamp":"2026-12-22T19:22:37.000Z","type":"response_item","payload":{"type":"message","role":role,"content":[{"text":t}]}});
        let used = |t: &str, i: u64| json!({"timestamp":t,"type":"token_usage_record","payload":{"usage":{"input_tokens":i,"cached_input_tokens":5,"output_tokens":7,"reasoning_output_tokens":1}}});
        let log = [
            json!({"timestamp":"2026-12-22T19:22:36.000Z","type":"session_meta","payload":{"base_instructions":{"text":"x".repeat(380)}}}),
            say("user", &"u".repeat(380)), say("assistant", &"r".repeat(380)), used("2026-12-22T19:22:39.500Z", 1000), used("2026-12-22T19:22:41.000Z", 1100),
            json!({"timestamp":"2026-12-22T19:22:42.000Z","type":"compacted","payload":{"message":"","replacement_history":[{"type":"message","role":"user","content":[{"text":"kept"}]}]}}),
            used("2026-12-22T19:22:43.000Z", 910),
        ];
        fs::write(&path, log.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")).unwrap();
        let v = read(&path).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        for r in v["requests"].as_array().unwrap() {
            let sum: f64 = r["mix"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).sum();
            assert!((sum - r["input"].as_f64().unwrap()).abs() < 0.01, "sum {sum}: {r}");
        }
        assert!((v["requests"][0]["mix"][TOOLS].as_f64().unwrap() - 800.0).abs() < 0.01);
        assert_eq!(v["requests"][0]["model_s"], 2.5);
        assert_eq!(v["requests"][0]["mix"][4], 0.0);
        assert!(v["requests"][1]["mix"][4].as_f64().unwrap() > 99.0);
        assert_eq!(v["requests"][2]["compacted"], true);
        assert_eq!(v["requests"][2]["mix"][4], 0.0);
    }

    #[test]
    fn the_last_size_counts() {
        let log = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":118000}}}}
{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":7400}}}}
{"type":"event_msg","payload":{"type":"token_count","info":null}}"#;
        assert_eq!(last_size(log.as_bytes()), 7400);
        assert_eq!(last_size("".as_bytes()), 0);
    }

    #[test]
    fn times_cross_months() {
        assert_eq!(seconds("2027-01-01T00:00:01.500Z").unwrap() - seconds("2026-12-31T23:59:59.000Z").unwrap(), 2.5);
        assert_eq!(seconds("2028-03-01T00:00:00Z").unwrap() - seconds("2028-02-28T00:00:00Z").unwrap(), 172800.0);
    }
}
