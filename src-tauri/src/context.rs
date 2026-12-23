//! The context length Basalt will use when it next starts, kept in the config file it was started with.
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const LEAST: u64 = 8192;
const MOST: u64 = 1 << 20;

fn option(args: &[String], name: &str) -> Option<String> {
    args.iter().enumerate().find_map(|(i, a)| {
        if a == name { args.get(i + 1).cloned() } else { a.strip_prefix(name)?.strip_prefix('=').map(str::to_string) }
    })
}

fn read(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Basalt's config could not be read: {e}"))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("Basalt's config is not valid: {e}"))
}

/// The config file of the Basalt that answers at the address Tephra uses.
fn config() -> Result<(PathBuf, Value), String> {
    let base = crate::basalt::base();
    let host = base.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
    let (name, port) = host.rsplit_once(':').unwrap_or((host, "80"));
    if !matches!(name, "127.0.0.1" | "localhost" | "[::1]") {
        return Err("Basalt runs on another computer, so set this there.".into());
    }
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).with_cwd(UpdateKind::Always));
    for process in system.processes().values() {
        let args: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if !args.iter().any(|a| a == "serve.server") {
            continue;
        }
        let Some(file) = option(&args, "--config") else { continue };
        let path = process.cwd().map(|c| c.join(&file)).unwrap_or_else(|| file.into());
        let Ok(found) = read(&path) else { continue };
        let at = option(&args, "--port").or_else(|| found["server"]["port"].as_u64().map(|p| p.to_string())).unwrap_or("8080".into());
        if at != port {
            continue;
        }
        if option(&args, "--max-context").is_some() {
            return Err("Basalt was started with --max-context, which overrides its config.".into());
        }
        return Ok((path, found));
    }
    Err("Start Basalt from a config file to set this here.".into())
}

fn model<'a>(config: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    let models = config["models"].as_array_mut()?;
    let i = if models.len() == 1 { 0 } else { models.iter().position(|m| m["alias"] == id)? };
    models.get_mut(i)
}

fn change(config: &mut Value, id: &str, tokens: u64) -> Result<(), String> {
    if !(LEAST..=MOST).contains(&tokens) {
        return Err(format!("The context length must be between {LEAST} and {MOST} tokens."));
    }
    model(config, id).ok_or("This model is not in Basalt's config.")?["max-context"] = json!(tokens);
    Ok(())
}

/// The length in the config, or null when it leaves the choice to Basalt.
#[tauri::command(async)]
pub fn basalt_context(id: String) -> Result<Value, String> {
    let (_, mut config) = config()?;
    Ok(model(&mut config, &id).ok_or("This model is not in Basalt's config.")?["max-context"].clone())
}

#[tauri::command(async)]
pub fn set_basalt_context(id: String, tokens: u64) -> Result<(), String> {
    let (path, mut config) = config()?;
    change(&mut config, &id, tokens)?;
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    // Written beside the file and swapped in, so Basalt never finds half a config.
    let fresh = path.with_extension("json.new");
    fs::write(&fresh, text).and_then(|_| fs::rename(&fresh, &path)).map_err(|e| format!("Basalt's config could not be saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_one_number_and_nothing_else() {
        let text = "{\n  \"engine\": {\n    \"vram\": 1\n  },\n  \"models\": [\n    {\n      \"alias\": \"a\",\n      \"max-context\": 262144,\n      \"kv\": \"int8\"\n    },\n    {\n      \"alias\": \"b\",\n      \"max-context\": 8192\n    }\n  ]\n}";
        let mut c: Value = serde_json::from_str(text).unwrap();
        change(&mut c, "a", 131072).unwrap();
        assert_eq!(serde_json::to_string_pretty(&c).unwrap(), text.replace("262144", "131072"));
        assert!(change(&mut c, "a", 100).is_err() && change(&mut c, "z", 131072).is_err());
    }

    /// Reads the running Basalt; it changes nothing.
    #[test]
    #[ignore]
    fn finds_the_running_basalt() {
        let (path, c) = config().unwrap();
        println!("{} {}", path.display(), c["models"][0]["max-context"]);
        println!("same layout: {}", fs::read_to_string(&path).unwrap() == serde_json::to_string_pretty(&c).unwrap());
    }
}
