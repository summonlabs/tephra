//! Tephra's own tested copies of Codex. A new version is downloaded beside the working one, checked, tried on a
//! small task by the window, and only then put to use. The user's own Codex install is never changed.

use crate::codex::{command, installed_codex};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

#[cfg(target_arch = "aarch64")]
const TARGET: (&str, &str) = ("win32-arm64", "aarch64-pc-windows-msvc");
#[cfg(not(target_arch = "aarch64"))]
const TARGET: (&str, &str) = ("win32-x64", "x86_64-pc-windows-msvc");

/// Every message Tephra sends or listens for, by the schema file that must still name it.
const USED: [(&str, &[&str]); 3] = [
    ("ClientRequest.json", &["initialize", "thread/start", "thread/resume", "thread/list", "thread/name/set", "thread/delete", "thread/fork", "thread/archive", "thread/compact/start",
        "turn/start", "turn/steer", "turn/interrupt", "fuzzyFileSearch"]),
    ("ServerNotification.json", &["turn/started", "turn/completed", "turn/diff/updated", "turn/plan/updated", "item/started",
        "item/completed", "item/agentMessage/delta", "item/reasoning/textDelta", "item/commandExecution/outputDelta",
        "item/fileChange/patchUpdated", "thread/tokenUsage/updated", "serverRequest/resolved", "mcpServer/startupStatus/updated", "error"]),
    ("ServerRequest.json", &["item/commandExecution/requestApproval", "item/fileChange/requestApproval", "mcpServer/elicitation/request"]),
];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    /// The version in use. None means the user's own install.
    current: Option<String>,
    /// What to go back to: a version, or empty text for the user's own install.
    previous: Option<String>,
    rejected: BTreeMap<String, String>,
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("engines"))
}

fn load(root: &Path) -> Store {
    fs::read(root.join("engines.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(root: &Path, store: &Store) -> Result<(), String> {
    let part = root.join("engines.json.part");
    fs::create_dir_all(root)
        .and_then(|_| fs::write(&part, serde_json::to_vec_pretty(store).unwrap()))
        .and_then(|_| fs::rename(&part, root.join("engines.json")))
        .map_err(|e| format!("could not save which Codex to use: {e}"))
}

fn program(root: &Path, version: &str) -> PathBuf {
    root.join(version).join("vendor").join(TARGET.1).join("bin").join(if cfg!(windows) { "codex.exe" } else { "codex" })
}

/// Versions become folder names, so only plain version text is accepted.
fn plain(version: &str) -> Result<&str, String> {
    let ok = !version.is_empty() && !version.starts_with('.') && version.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c));
    ok.then_some(version).ok_or_else(|| format!("{version:?} is not a version"))
}

/// The Codex to run: one version if asked for, else the tested copy, else the user's own install.
pub fn find(app: &AppHandle, version: Option<&str>) -> Result<PathBuf, String> {
    let root = root(app)?;
    if let Some(v) = version {
        return Ok(program(&root, plain(v)?));
    }
    if let Some(p) = std::env::var_os("TEPHRA_CODEX") {
        return Ok(p.into());
    }
    if let Some(p) = load(&root).current.map(|v| program(&root, &v)).filter(|p| p.is_file()) {
        return Ok(p);
    }
    installed_codex().ok_or_else(|| "Tephra needs Codex, the engine that does the work.".into())
}

fn version_of(codex: &Path) -> Result<String, String> {
    let out = command(codex).arg("--version").output().map_err(|e| format!("Codex could not start: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().last().map(String::from).ok_or_else(|| "Codex did not say its version".into())
}

/// Downloads use the security built into the operating system.
fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(3600)))
        .build()
        .into()
}

fn registry(what: &str) -> Result<Value, String> {
    let base = std::env::var("TEPHRA_REGISTRY").unwrap_or_else(|_| "https://registry.npmjs.org".into());
    let text = agent()
        .get(format!("{base}/@openai%2fcodex/{what}"))
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("could not reach the Codex downloads: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("the Codex downloads sent an unreadable reply: {e}"))
}

#[tauri::command(async)]
pub fn engine_info(app: AppHandle) -> Result<Value, String> {
    let root = root(&app)?;
    let store = load(&root);
    for refused in store.rejected.keys().filter(|v| plain(v).is_ok()) {
        let _ = fs::remove_dir_all(root.join(refused)); // half a gigabyte each
    }
    let version = find(&app, None).ok().and_then(|p| version_of(&p).ok());
    Ok(json!({ "version": version, "canGoBack": store.previous.is_some(), "rejected": store.rejected }))
}

/// The newest released version. Asks the public npm registry and sends nothing about the user.
#[tauri::command(async)]
pub fn engine_latest() -> Result<String, String> {
    let latest = registry("latest")?;
    Ok(plain(latest["version"].as_str().unwrap_or_default())?.into())
}

struct Counted<'a, R, D> {
    from: R,
    hash: D,
    done: u64,
    told: u64,
    total: u64,
    progress: &'a Channel<[u64; 2]>,
}
impl<R: Read, D: Digest> Read for Counted<'_, R, D> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.from.read(buf)?;
        self.hash.update(&buf[..n]);
        self.done += n as u64;
        if self.done - self.told > 1 << 20 || n == 0 {
            self.told = self.done;
            let _ = self.progress.send([self.done, self.total]);
        }
        Ok(n)
    }
}

/// Downloads a version beside the working one and checks it against the registry's SHA-512 before unpacking it.
#[tauri::command(async)]
pub fn engine_download(app: AppHandle, version: String, progress: Channel<[u64; 2]>) -> Result<(), String> {
    let root = root(&app)?;
    let version = plain(&version)?;
    if program(&root, version).is_file() {
        return Ok(());
    }
    let dist = registry(&format!("{version}-{}", TARGET.0))?["dist"].take();
    let url = dist["tarball"].as_str().ok_or("this version has no download for this PC")?;
    let want = dist["integrity"].as_str().and_then(|i| i.strip_prefix("sha512-")).ok_or("the download has no checksum")?;

    let work = root.join(format!(".new-{version}"));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = fetch(url, want, &work, &progress).and_then(|_| {
        // Virus scanners hold new programs open for a moment, so the last step may need a few tries.
        let mut tries = 0;
        loop {
            match fs::rename(work.join("package"), root.join(version)) {
                Ok(()) => return Ok(()),
                Err(_) if tries < 20 => { tries += 1; std::thread::sleep(Duration::from_millis(500)); }
                Err(e) => return Err(format!("could not put the new Codex in place: {e}")),
            }
        }
    });
    let _ = fs::remove_dir_all(&work);
    result?;
    if !program(&root, version).is_file() {
        let _ = fs::remove_dir_all(root.join(version));
        return Err("the download did not contain Codex for this PC".into());
    }
    Ok(())
}

/// Saves a file and returns its checksum, telling how many bytes of how many are in as it goes.
pub fn download<D: Digest>(url: &str, file: &Path, progress: &Channel<[u64; 2]>) -> Result<Vec<u8>, String> {
    let reply = agent().get(url).call().map_err(|e| format!("the download failed: {e}"))?;
    let total = reply.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut from = Counted { from: reply.into_body().into_reader(), hash: D::new(), done: 0, told: 0, total, progress };
    let mut to = fs::File::create(file).map_err(|e| e.to_string())?;
    std::io::copy(&mut from, &mut to).and_then(|_| to.flush()).map_err(|e| format!("the download stopped: {e}"))?;
    Ok(from.hash.finalize().to_vec())
}

fn fetch(url: &str, want: &str, work: &Path, progress: &Channel<[u64; 2]>) -> Result<(), String> {
    let file = work.join("codex.tgz");
    if base64::engine::general_purpose::STANDARD.encode(download::<Sha512>(url, &file, progress)?) != want {
        return Err("the download was damaged, so it was thrown away".into());
    }
    let packed = fs::File::open(&file).map_err(|e| e.to_string())?;
    // unpack() refuses paths that lead outside the folder.
    tar::Archive::new(flate2::read::GzDecoder::new(packed)).unpack(work).map_err(|e| format!("could not unpack Codex: {e}"))
}

/// Confirms the program runs, is the version it claims, and still knows every message Tephra uses.
#[tauri::command(async)]
pub fn engine_check(app: AppHandle, version: String) -> Result<(), String> {
    let codex = find(&app, Some(&version))?;
    let says = version_of(&codex)?;
    if says != version {
        return Err(format!("it calls itself {says}"));
    }
    let out = root(&app)?.join(".schema");
    let _ = fs::remove_dir_all(&out);
    let made = command(&codex).args(["app-server", "generate-json-schema", "--experimental", "--out"]).arg(&out).output();
    let missing: Vec<&str> = USED
        .iter()
        .flat_map(|(file, names)| {
            let text = fs::read_to_string(out.join(file)).unwrap_or_default();
            names.iter().filter(move |n| !text.contains(&format!("\"{n}\""))).copied()
        })
        .collect();
    let _ = fs::remove_dir_all(&out);
    made.map_err(|e| format!("Codex could not start: {e}"))?;
    match missing[..] {
        [] => Ok(()),
        [one] => Err(format!("it no longer has {one}, which Tephra needs")),
        [first, ..] => Err(format!("it no longer has {first} and {} other messages Tephra needs", missing.len() - 1)),
    }
}

/// Puts a tested version to use, keeping the one before it to go back to.
#[tauri::command(async)]
pub fn engine_accept(app: AppHandle, version: String) -> Result<(), String> {
    let root = root(&app)?;
    let mut store = load(&root);
    let old = store.current.replace(plain(&version)?.into());
    store.previous = Some(old.clone().unwrap_or_default());
    save(&root, &store)?;
    for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() && name != version && Some(&name) != old.as_ref() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

#[tauri::command(async)]
pub fn engine_reject(app: AppHandle, version: String, reason: String) -> Result<(), String> {
    let root = root(&app)?;
    let mut store = load(&root);
    let _ = fs::remove_dir_all(root.join(plain(&version)?));
    store.rejected.insert(version, reason);
    save(&root, &store)
}

/// Returns to the Codex used before the last update, and does not offer that update again.
#[tauri::command(async)]
pub fn engine_go_back(app: AppHandle) -> Result<(), String> {
    let root = root(&app)?;
    let mut store = load(&root);
    let previous = store.previous.take().ok_or("there is no earlier Codex to go back to")?;
    if let Some(bad) = std::mem::replace(&mut store.current, Some(previous).filter(|v| !v.is_empty())) {
        store.rejected.insert(bad, "You went back from it.".into());
    }
    save(&root, &store)
}

fn trial_dir() -> PathBuf {
    std::env::temp_dir().join("tephra-trial")
}

/// A small throwaway project for the test task.
#[tauri::command(async)]
pub fn trial_open() -> Result<String, String> {
    let dir = trial_dir();
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)
        .and_then(|_| fs::write(dir.join("rock.txt"), "basalt\n"))
        .map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().into_owned())
}

/// Returns what the test task left in its file, then clears everything the test made.
#[tauri::command(async)]
pub fn trial_close(app: AppHandle, engine: tauri::State<crate::codex::Engine>) -> String {
    engine.stop("trial");
    let made = fs::read_to_string(trial_dir().join("rock.txt")).unwrap_or_default();
    let _ = fs::remove_dir_all(trial_dir());
    if let Ok(data) = app.path().app_data_dir() {
        let _ = fs::remove_dir_all(data.join("codex-trial"));
    }
    made.trim().into()
}
