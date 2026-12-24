// Opens Tephra under a test name, with its own data and off the screen, and drives it with real mouse and key input.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

export const root = path.resolve(import.meta.dirname, "..");
const ID = "com.summonlabs.tephra.test", PORT = 9338;
export const data = path.join(process.env.APPDATA, ID), local = path.join(process.env.LOCALAPPDATA, ID);
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const pageErrors = [], sent = [];
let app, ws, n = 0;
const waiting = {};

export function build() {
  const conf = JSON.parse(fs.readFileSync(path.join(root, "src-tauri/tauri.conf.json"), "utf8"));
  const window = { ...conf.app.windows[0], x: -4000, y: 100, focus: false, visible: false, skipTaskbar: true };
  const file = path.join(root, "src-tauri/target/test.json");
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ identifier: ID, productName: "Tephra Test", app: { windows: [window] } }));
  execFileSync("npx", ["tauri", "build", "--debug", "--no-bundle", "--config", `"${file}"`], { cwd: root, shell: true, stdio: "pipe", env: { ...process.env, CARGO_TARGET_DIR: path.join(root, "src-tauri/target/ui"), CARGO_BUILD_JOBS: "4" } });
}

export const cmd = (method, params = {}) => new Promise((r) => { waiting[++n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
export async function js(expression) {
  let r;
  // The page cannot be asked for a moment while it reloads or changes its zoom.
  for (let i = 0; i < 5; i++, await sleep(100)) if (!(r = await cmd("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).failed) break;
  if (r.failed) throw new Error(r.failed);
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description?.split("\n")[0] ?? "script failed");
  return r.result?.value;
}
export async function until(expression, ms = 8000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(60)) if (await js(expression).catch(() => false)) return true;
  return false;
}

// Dialogs and notifications are answered here, so the test never opens one on the screen.
const STUBS = `(() => {
  const real = window.fetch; window.__calls = []; window.__dialog = null;
  window.fetch = (url, init) => {
    const name = decodeURIComponent(String(url?.url ?? url).split("localhost/")[1] ?? "");
    if (name.startsWith("plugin:dialog|") || name === "notify" || name === "set_admin") {
      const body = init?.body; let args = {}; try { args = JSON.parse(typeof body === "string" ? body : new TextDecoder().decode(body)); } catch {}
      window.__calls.push({ name, args });
      return Promise.resolve(new Response(JSON.stringify(name === "notify" || name === "set_admin" ? null : window.__dialog), { headers: { "Tauri-Response": "ok", "content-type": "application/json" } }));
    }
    // Whether Windows gave the hidden window the focus is chance; Tephra notifies only without it.
    if (name === "plugin:window|is_focused") return Promise.resolve(new Response("false", { headers: { "Tauri-Response": "ok", "content-type": "application/json" } }));
    return real(url, init);
  };
})()`;

/** Never beside a Tephra in use: a test could reach that one, whose model may act on the PC. */
function alone() {
  const others = execFileSync("powershell.exe", ["-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"name='tephra.exe'\" | ForEach-Object { \"$($_.ProcessId) $($_.ExecutablePath)\" }"]).toString().split(/\r?\n/)
    // One that runs as administrator does not tell its path. It is not the test copy either.
    .filter((l) => l.trim() && !l.toLowerCase().includes("\\target\\ui\\debug\\"));
  if (others.length) throw new Error("Tephra is open. Tests run only while it is closed.");
}

/** With a sound file, the window hears that file in place of the microphone. */
export async function launch(hears) {
  alone();
  const exe = fs.readdirSync(path.join(root, "src-tauri/target/ui/debug")).find((f) => /^tephra.*\.exe$/i.test(f));
  app = spawn(path.join(root, "src-tauri/target/ui/debug", exe), [], { stdio: "ignore", env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT} --disable-features=CalculateNativeWinOcclusion --mute-audio${hears ? ` --use-fake-device-for-media-stream --use-file-for-fake-audio-capture=${hears}` : ""}` } });
  let page;
  for (let i = 0; i < 100 && !page; i++, await sleep(200)) page = await fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json()).then((l) => l.find((t) => t.type === "page")).catch(() => null);
  if (!page) throw new Error("The window did not open.");
  ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    waiting[d.id]?.(d.result ?? { failed: d.error?.message ?? "no reply" });
    if (d.method === "Runtime.exceptionThrown") pageErrors.push(d.params.exceptionDetails.exception?.description?.split("\n").slice(0, 2).join(" ") ?? d.params.exceptionDetails.text);
    if (d.method === "Runtime.consoleAPICalled" && d.params.type === "error") pageErrors.push(d.params.args.map((a) => a.value ?? a.description).join(" "));
  };
  await cmd("Runtime.enable"); await cmd("Page.enable");
  await cmd("Emulation.setFocusEmulationEnabled", { enabled: true }); // whatever else opens on the PC meanwhile
  await cmd("Page.addScriptToEvaluateOnNewDocument", { source: STUBS });
}
export async function reload() { await js("window.__old = 1"); await cmd("Page.reload"); await until("!window.__old && !!document.querySelector('aside')", 10000); }
export async function quit() {
  if (!app || app.exitCode !== null) return;
  app.kill();
  await Promise.race([new Promise((r) => app.once("exit", r)), sleep(5000)]);
}
export const shot = async (file) => fs.writeFileSync(file, Buffer.from((await cmd("Page.captureScreenshot")).data, "base64"));

/** An element by CSS, or by CSS and the text it holds: "button=Send". */
const FIND = `((s) => { let cut = s.replace(/\\[[^\\]]*\\]/g, (m) => "#".repeat(m.length)).indexOf("="); if (cut < 0) cut = s.length;
  const text = s.slice(cut + 1), all = [...document.querySelectorAll(s.slice(0, cut))].filter((e) => e.getClientRects().length);
  return !text ? all[0] : all.find((e) => e.textContent.trim() === text) ?? all.find((e) => e.textContent.includes(text)); })`;
export const has = (s) => js(`!!${FIND}(${JSON.stringify(s)})`);
export const read = (s) => js(`${FIND}(${JSON.stringify(s)})?.innerText?.replace(/\\s+/g, " ").trim() ?? null`);
export const appears = (s, ms) => until(`!!${FIND}(${JSON.stringify(s)})`, ms);
export const goes = (s, ms) => until(`!${FIND}(${JSON.stringify(s)})`, ms);

async function spot(s) {
  // Menus fade in and some buttons appear only under the mouse, so do as a person would: go there and look again.
  let at;
  for (const end = Date.now() + 2000; ; await sleep(100)) {
    at = await look(s);
    if (typeof at !== "string") return at;
    if (Date.now() > end) throw new Error(`${s} ${at}`);
    const p = await js(`(() => { const r = ${FIND}(${JSON.stringify(s)})?.getBoundingClientRect(); return r?.width ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`);
    if (p) await cmd("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
  }
}
const look = (s) => js(`(async () => { const e = ${FIND}(${JSON.stringify(s)}); if (!e) return "missing"; e.scrollIntoView({ block: "nearest" }); await new Promise((r) => setTimeout(r, 180));
    const r = e.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2, top = document.elementFromPoint(x, y);
    return !r.width ? "has no size" : e.contains(top) || top?.contains(e) && top.tagName !== "MAIN" ? { x, y } : "is covered by " + (top?.className || top?.tagName); })()`);
export async function hover(s) { await cmd("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await spot(s)) }); await sleep(180); }
export async function click(s, count = 1) {
  const p = await spot(s);
  await cmd("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
  for (let c = 1; c <= count; c++) for (const type of ["mousePressed", "mouseReleased"]) await cmd("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: c });
  await sleep(60);
}
const KEYS = { Enter: [13, "\r"], Escape: [27], Tab: [9], ArrowDown: [40], ArrowUp: [38], Backspace: [8], " ": [32, " "] };
export async function key(k, mods = 0) {
  const [code, text] = KEYS[k] ?? [k.toUpperCase().charCodeAt(0)];
  const e = { key: k, code: k.length === 1 && k !== " " ? `Key${k.toUpperCase()}` : k, windowsVirtualKeyCode: k === "," ? 188 : code, modifiers: mods };
  await cmd("Input.dispatchKeyEvent", { type: "keyDown", ...e, ...(text && !(mods & 2) ? { text } : {}) });
  await cmd("Input.dispatchKeyEvent", { type: "keyUp", ...e });
  await sleep(50);
}
export const CTRL = 2, SHIFT = 8;
export const type = async (text) => { await cmd("Input.insertText", { text }); await sleep(40); };
/** Replaces what a box holds, as a person would: click, select all, type, Enter. */
export async function enter(s, text, last = "Enter") { await click(s); await key("a", CTRL); await js("document.execCommand('selectAll')"); if (text) await type(text); else await key("Backspace"); if (last) await key(last); await sleep(120); }
export async function say(text, how = "Enter") { await click("textarea"); await type(text); if (how) await key(how); }
/** Starts the test copy once more, and says what became of that. */
export async function second() {
  const exe = fs.readdirSync(path.join(root, "src-tauri/target/ui/debug")).find((f) => /^tephra.*\.exe$/i.test(f));
  const other = spawn(path.join(root, "src-tauri/target/ui/debug", exe), [], { stdio: "ignore" });
  const end = await Promise.race([new Promise((r) => other.once("exit", (code) => r(`exited ${code}`))), sleep(6000).then(() => "still running")]);
  if (end === "still running") other.kill();
  return end;
}
