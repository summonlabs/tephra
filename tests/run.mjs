// Tests the whole window: node tests/run.mjs [--build] [part ...]
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { b, server } from "./basalt.mjs";
import * as w from "./window.mjs";
const { appears, build, click, CTRL, enter, goes, has, hover, js, key, pageErrors, read, reload, say, SHIFT, sleep, type, until } = w;

const args = process.argv.slice(2), only = args.filter((a) => !a.startsWith("--"));
const failures = [];
let passed = 0, part = "";
const shots = path.join(w.root, "src-tauri/target/ui-shots");
fs.rmSync(shots, { recursive: true, force: true }); fs.mkdirSync(shots, { recursive: true });
async function check(name, ok, note = "") {
  if (ok) return void passed++;
  const file = `${failures.length + 1}.png`;
  await w.shot(path.join(shots, file)).catch(() => {});
  failures.push(`${part}: ${name}${note !== "" ? ` (${String(note).slice(0, 260)})` : ""} [${file}]`);
  console.log("  FAIL", failures.at(-1));
}
const same = (name, got, want) => check(name, got === want, `got ${JSON.stringify(got)}, wanted ${JSON.stringify(want)}`);
const project = fs.mkdtempSync(path.join(os.tmpdir(), "tephra ui "));
fs.mkdirSync(path.join(project, "src")); fs.writeFileSync(path.join(project, "src", "lava flow.js"), "1;\n"); fs.writeFileSync(path.join(project, "readme.md"), "hi\n");

const busy = `document.querySelector(".composer .stop, .status.live") || [...document.querySelectorAll(".composer button")].some((x) => x.textContent === "Queue")`;
const idle = async (ms = 20000) => {
  // Work takes a moment to begin after a message is sent.
  await until(`${busy} || document.querySelector(".content .error") || [...document.querySelectorAll(".turn")].at(-1)?.querySelector(".md, .badge")`, 3000);
  await sleep(150);
  return until(`!(${busy})`, ms);
};
const answer = () => js(`[...document.querySelectorAll(".turn")].at(-1)?.querySelector(":scope > .md")?.innerText.trim() ?? ""`);
const lastly = (css) => js(`[...document.querySelectorAll(${JSON.stringify(css)})].at(-1)?.innerText.replace(/\\s+/g, " ").trim() ?? ""`);
const value = (label) => js(`document.querySelector('[aria-label="${label}"]')?.value`);
const saved = () => js("JSON.parse(localStorage.settings ?? '{}')");
const ready = (ms = 30000) => until(`!!document.querySelector(".model")?.textContent && document.querySelector(".stats")?.innerText !== "Connecting"`, ms);
const settings = async (tab = "Settings") => { if (await has(".side-panel [role=tab][aria-selected=true]=" + tab)) return; if (!(await has(".side-panel [role=tab]"))) await click('[aria-label="Settings"]'); await click(".side-panel [role=tab]=" + tab); };
const closePanel = async () => { if (await has(".side-panel")) await click("[aria-label=\"Close panel\"]"); };
const inProject = async () => { await js(`window.__dialog = ${JSON.stringify(project)}`); await click("button.new"); await click("[data-dock-surface=tray] button=Add folder"); await until(`document.querySelector("[data-dock-surface=tray] button").textContent.startsWith("tephra ui")`); };
const mode = async (label) => { if ((await read('[aria-label="Permissions"]')) === label) return; await click('[aria-label="Permissions"]'); await click("[data-component=menu-v2-content] [role=option] span=" + label); };
const act = async (name) => { await hover(".session.on .pick"); await click(".session.on .tools"); await click("[role=menuitem]=" + name); };

/** Nothing may stick out sideways, hold text cut off without dots, or be a button without a name. */
async function layout(name) {
  await sleep(220); // panels slide in
  const bad = await js(`(() => { const out = [], W = innerWidth;
    for (const e of document.querySelectorAll(".app *")) { const r = e.getBoundingClientRect(); if (!r.width || !r.height) continue; const c = getComputedStyle(e);
      if (e.closest("svg, pre, .bars, .tools, .md table, .sr-only, [data-slot=switch-input], [data-component=resize-handle]")) continue;
      if (r.right > W + 1 || r.left < -1) out.push("off the side: " + (e.className || e.tagName) + " " + e.textContent.slice(0, 30));
      if (e.tagName === "BUTTON" && !(e.textContent.trim() || e.getAttribute("aria-label"))) out.push("unnamed button " + e.className);
      if (e.children.length === 0 && e.textContent.trim() && e.scrollWidth > e.clientWidth + 1 && c.display !== "inline" && c.textOverflow !== "ellipsis" && c.overflow !== "auto") out.push("cut text: " + e.textContent.slice(0, 40));
    }
    for (const box of document.querySelectorAll("[data-dock-surface=tray], .go, footer, [role=tablist], .setting, .pair, .titlebar, .outcome, .side-panel > header")) { const k = [...box.children].filter((e) => e.getClientRects().length).map((e) => [e, e.getBoundingClientRect()]);
      for (let i = 0; i < k.length; i++) for (let j = i + 1; j < k.length; j++) { const [p, q] = [k[i][1], k[j][1]];
        if (getComputedStyle(k[i][0]).position !== "absolute" && getComputedStyle(k[j][0]).position !== "absolute" && p.left < q.right - 1.5 && q.left < p.right - 1.5 && p.top < q.bottom - 1.5 && q.top < p.bottom - 1.5) out.push("overlap in " + box.className + ": " + k[i][0].textContent.slice(0, 20) + " / " + k[j][0].textContent.slice(0, 20)); } }
    const side = document.querySelector("aside").getBoundingClientRect();
    for (const e of document.querySelectorAll("aside *")) { const r = e.getBoundingClientRect(); if (r.width && r.right > side.right + 1 && !e.closest(".tools, .pick, svg, h2, [data-component=resize-handle]")) out.push("out of the sidebar: " + (e.getAttribute("aria-label") || e.className || e.tagName)); }
    return [...new Set(out)].slice(0, 6).join("; "); })()`);
  const gap = await js(`(() => { const r = (s) => document.querySelector(s).getBoundingClientRect().right; return Math.abs(Math.round(r(".composer textarea") - r(".go"))); })()`);
  if (args.includes("--shots")) await w.shot(path.join(shots, `see ${name}.png`));
  await check(`layout ${name}`, !bad && gap <= 1, bad || `the buttons sit ${gap}px from the right`);
}

const parts = {
  async start() {
    await check("opens with the start screen", await appears("h1[aria-label=Tephra]"));
    same("says what it is for", await read(".made"), "The coding harness for Basalt");
    await settings();
    await enter('[aria-label="Basalt address"]', "nonsense");
    await check("a wrong address is explained", /must look like/.test(await read(".settings .error")), await read(".settings .error"));
    await enter('[aria-label="Basalt address"]', "127.0.0.1:9911/v1/");
    await check("an address without http:// is refused or understood", (await has(".settings .error")) || (await saved()).address?.includes("9911"));
    await enter('[aria-label="Basalt address"]', "http://127.0.0.1:9911");
    await check("a right address clears the message", !(await has(".settings .error")));
    await check("connects to that address", await until(`document.querySelector(".model")?.textContent === "stand-in-30b"`, 30000), await read(".model"));
    await closePanel();
    await check("Send is off with nothing typed", await js(`document.querySelector(".composer [aria-label=Send]").disabled`));
    await click("textarea"); await key("Enter");
    await check("Enter with nothing typed does nothing", await has("h1[aria-label=Tephra]"));
    await layout("start");
  },
  async chat() {
    await inProject();
    await click("textarea"); await type("line one"); await key("Enter", SHIFT); 
    await js(`document.execCommand("insertText", false, "\\n")`); await type("line two");
    await check("the box grows with its lines", (await js(`document.querySelector("textarea").offsetHeight`)) > 50);
    await key("Enter");
    await check("the message shows at once", await appears(".user"));
    await check("the box empties and shrinks", await js(`(() => { const t = document.querySelector("textarea"); return !t.value && t.offsetHeight < 50; })()`));
    await idle();
    await check("the answer arrives", (await answer()).startsWith("You said: line one"), await answer());
    same("the session is named after the message", await read(".session.on .pick"), "line one");
    await check("the title bar names it", (await read(".titlebar .name")).endsWith("line one"), await read(".titlebar .name"));
    await check("it is listed under its folder", (await read("nav h2")).startsWith("tephra ui"), await read("nav h2"));
    await sleep(1200);
    const bar = await read(".stats");
    await check("speed, cache and context fill in", /123 tok\/s/.test(bar) && /80% cached/.test(bar) && /of 131k/.test(bar), bar);
    await say("show markdown"); await idle();
    await check("markdown is drawn", await js(`!!document.querySelector(".md strong") && !!document.querySelector(".md table") && !!document.querySelector(".md li")`));
    await check("code is colored", await has(".md .hljs-keyword"));
    await check("page code in an answer cannot run", !(await js("window.hacked")));
    await click(".code .copy"); await check("Copy says so", await until(`/copied/i.test(document.querySelector(".code .copy").textContent)`, 1500), await read(".code .copy"));
    await layout("markdown");
    await say("long ".repeat(400).trim()); await idle();
    await check("a long message is folded", await has(".clipped"));
    await click(".more=Show all"); await check("Show all opens it", !(await has(".clipped")));
    await click(".more=Show less"); await check("Show less folds it", await has(".clipped"));
    const long = "x".repeat(300); await say(long); await idle(); await layout("long word");
    await say("prefill: go");
    const seen = new Set();
    for (const end = Date.now() + 3500; Date.now() < end; await sleep(60)) seen.add(await read(".stats"));
    const reads = [...seen].map((t) => t.match(/(\d+)% read/)?.[1]).filter(Boolean).map(Number);
    await check("prefill moves while a prompt is read", new Set(reads).size > 3 && reads.every((r, i) => !i || r >= reads[i - 1]), reads.join());
    await check("the bar never shows dots or NaN", ![...seen].some((t) => /NaN|undefined|Infinity|…/.test(t)), [...seen].join("|"));
    await idle(); await check("the prefill number stays", /prefill/.test(await read(".stats")), await read(".stats"));
  },
  async work() {
    await inProject(); await mode("Full"); await settings(); const checker = `[...document.querySelectorAll(".setting")].find((x) => x.innerText.startsWith("Checker"))`;
    await check("the checker is off at first", !(await js(`${checker}.querySelector("[role=switch]").checked`))); await js(`${checker}.querySelector("[data-slot=switch-control]").setAttribute("data-t", "checker")`); await click(`[data-t="checker"]`); await closePanel();
    await say("run: Write-Output lava"); await idle(40000);
    await check("a finished command folds to one line", /^Worked.*ran 1 command/.test(await read(".turn .status")), await read(".turn .status"));
    same("its answer shows", await answer(), "Ran it.");
    await click(".turn .status [data-slot=collapsible-trigger]"); await check("the line opens the steps", await has(".steps .row"));
    await click(".steps .row [data-slot=collapsible-trigger]"); await check("the command shows its output", /lava/.test(await read(".steps .output")), await read(".steps .output"));
    await check("the thought shows", /I should run this/.test(await read(".steps")));
    await check("a command that worked is not marked failed", !(await has(".steps .minus")), await read(".steps"));
    await click(".turn .status [data-slot=collapsible-trigger]"); await check("the line closes them", !(await has(".steps")));
    await say("run: cmd /c exit 3"); await idle(40000);
    await js(`[...document.querySelectorAll(".turn .status [data-slot=collapsible-trigger]")].at(-1).click()`);
    await check("a failed command shows its exit code", /exit [13]/.test(await js(`[...document.querySelectorAll(".turn")].at(-1).innerText`)));
    b.checks = 0;
    await say("write: one.js please, twice");
    // Between the verdict and the send-back nothing runs for a moment, so wait for the last verdict.
    await until(`/^Checked after/.test([...document.querySelectorAll(".badge [data-slot=collapsible-trigger]")].at(-1)?.innerText.trim() ?? "")`, 60000); await idle(60000);
    await check("the file is written", fs.existsSync(path.join(project, "one.js")));
    await check("the checker sends unfinished work back", fs.existsSync(path.join(project, "second.txt")));
    await check("the badge says Checked", /^Checked after 2 rounds/.test(await lastly(".badge [data-slot=collapsible-trigger]")), await lastly(".badge [data-slot=collapsible-trigger]"));
    await js(`[...document.querySelectorAll(".badge [data-slot=collapsible-trigger]")].at(-1).click()`); await check("the badge opens", /second half is missing/.test(await lastly(".badge")), await lastly(".badge"));
    await check("the change count is right", /^2 files changed \+3 −0/.test(await read(".changed")), await read(".changed"));
    await js(`[...document.querySelectorAll(".changed")].at(-1).click()`); await check("Changes opens", (await js(`document.querySelectorAll(".side-panel .file").length`)) === 2);
    await check("the changed line shows", /const one = 1;/.test(await read(".side-panel .diff")));
    await layout("changes");
    await click(".side-panel [role=tab]=Whole session"); await check("Whole session lists them too", (await js(`document.querySelectorAll(".side-panel .file").length`)) === 2);
    await click('[aria-label="Settings"]'); await check("Settings replaces Changes", (await has(".settings")) && !(await has('[aria-label="Changes"]')));
    for (const [view, wants] of [["Messages only", ".turn"], ["Quiet", ".group"], ["Compact", ".group"], ["Detailed", ".file"], ["Everything", ".row"], ["Folded", ".turn .status"]]) {
      await click('[aria-label="Chat view"]'); await click("[data-component=menu-v2-content] [role=option] span=" + view);
      await check(`view ${view} draws the work`, await appears(wants, 2000)); await check(`view ${view} keeps the answer`, !!(await answer()) || view !== "Folded");
      if (view === "Compact") {
        const row = ".thought:not(.group)";
        await check("a thought is one closed row with its heading", /^Thought\s+I should run this/.test(await read(row)) && !(await has(row + " .text")), await read(row));
        await js(`document.querySelector("${row} [data-slot=collapsible-trigger]").click()`); await check("and opens to all of it", await appears(row + " .text", 2000)); await check("without its heading twice", await js(`!document.querySelector("${row}").querySelector(".what")`));
      }
      await layout(`view ${view}`);
    }
    await reload(); await ready();
    await click(".session .pick=run: Write-Output lava"); await appears(".turn");
    await check("a reopened session shows its work", /Ran it\./.test(await read(".content")) && (await js(`document.querySelectorAll(".turn").length`)) === 3, await js(`document.querySelectorAll(".turn").length`));
    await check("and the checker's verdict", /Checked after 2 rounds/.test(await read(".content")));
    await check("and what the command took", /Worked/.test(await read(".turn .status")), await read(".turn .status"));
  },
  async stopping() {
    await inProject(); await mode("Full"); await say("play: until I stop you"); await idle(); await say("play: close it now"); await idle(); const n = b.asked.length;
    await sleep(3000); same("when the model is done, nothing starts it again", b.asked.length, n); same("no message but the user's own", await js(`document.querySelectorAll(".user").length`), 2);
  },
  async remote() {
    await inProject(); await mode("Full"); await settings();
    const flip = async (name = "Local address") => { await js(`document.querySelectorAll("[data-t]").forEach((x) => x.removeAttribute("data-t")); [...document.querySelectorAll(".setting")].find((x) => x.innerText.startsWith("${name}")).querySelector("[data-slot=switch-control]").setAttribute("data-t", "remote")`); await click(`[data-t="remote"]`); };
    await check("no address at first", !(await has(".settings .link"))); await flip();
    await check("the switch shows an address", await appears(".settings .link code", 5000)); await layout("remote");
    const url = await read(".settings .link code"); await check("it is on this PC", /^http:\/\/127\.0\.0\.1:77\d\d$/.test(url), url);
    const ask = (path, more = {}, headers = { "X-Tephra": "1" }) => fetch(`${url}/${path}`, { ...more, headers });
    const order = (o) => ask("do", { method: "POST", body: JSON.stringify(o) }).then((r) => r.status);
    const seen = async (test, ms = 15000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) { const { parts } = await ask("state?since=0").then((r) => r.json()).catch(() => ({})); if (!parts?.base) continue;
      const chat = parts.base.active, s = parts[`s/${chat}`], items = Object.entries(parts).filter(([k]) => k.startsWith("i/")).sort((a, b) => a[0].slice(2) - b[0].slice(2)).map(([, v]) => v);
      const view = { parts, items, chat, ready: parts.base.phase === "ready", busy: !!(s?.turn || s?.checking), asks: parts.base.approvals, said: items.filter((i) => i.type === "userMessage" || i.type === "agentMessage").map((i) => ({ text: i.text ?? i.content.map((c) => c.text ?? "").join("") })) };
      if (test(view)) return view; } };
    const call = async (name, ...args) => { const v = await seen(() => true); return ask("call", { method: "POST", body: JSON.stringify({ name, args, chat: v.chat, folder: v.parts.base.folder }) }).then((r) => r.json()); };
    await check("the page opens", await fetch(url).then((r) => r.status === 200)); await check("by localhost too", await fetch(url.replace("127.0.0.1", "localhost")).then((r) => r.status === 200));
    same("another web page cannot give orders", (await ask("do", { method: "POST", body: '{"do":"new"}' }, {})).status, 403);
    const named = (host) => new Promise((done) => http.get(url, { headers: { host } }, (r) => { r.resume(); done(r.statusCode); })); same("nor one that takes this address for its own", await named("evil.example:7777"), 403);
    same("nonsense is refused", (await ask("do", { method: "POST", body: "{" })).status, 400);
    same("an order arrives", await order({ do: "send", chat: null, text: "hello from the phone" }), 204);
    const v = await seen((v) => !v.busy && v.said.length === 2); same("the answer comes back", v?.said[1].text, "You said: hello from the phone"); await check("the window shows it too", await has(".user=hello from the phone"));
    await order({ do: "send", chat: v.chat, text: "slow: 400" }); await check("work shows as it goes", await seen((x) => x.busy && x.said.at(-1).text.includes("word3")));
    await order({ do: "stop", chat: v.chat }); await check("Stop stops it", await seen((x) => !x.busy, 5000));
    await order({ do: "new" }); await check("New clears the page", await seen((x) => !x.chat && !x.said.length)); await order({ do: "open", chat: v.chat }); await check("a chat opens again", await seen((x) => x.chat === v.chat && x.said.length));
    // Everything else a device can do goes by the name of what the window does.
    await call("choose", "effort", "low"); await check("thinking can be chosen", await seen((x) => x.parts.base.effort === "low")); await call("choose", "effort", "high");
    await call("rename", v.chat, "From the phone"); await check("a chat can be renamed", await appears(".session .pick=From the phone", 3000));
    await call("pin", v.chat, true); await check("and pinned", await seen((x) => x.parts.settings.pinned.includes(v.chat))); await call("pin", v.chat, false);
    const first = (await seen(() => true)).items.find((i) => i.type === "userMessage"), draft = (await call("edit", v.chat, { id: first.id })).value;
    same("a message goes back into the phone's box", draft?.text, "hello from the phone"); same("and not into the PC's", await js(`document.querySelector("textarea").value`), ""); await check("and that can be undone", (await seen((x) => x.parts.extra.undo)) && !(await call("undoEdit")).error && await seen((x) => x.chat === v.chat));
    await call("choose", "mode", "ask"); await call("submit", "ask: Write-Output allowed", []); const asked = await seen((x) => x.asks.length, 20000); await check("a request for permission shows", !!asked); await call("decide", { id: asked?.asks[0]?.id }, "accept"); await check("and can be given", await seen((x) => !x.busy && x.said.at(-1).text === "Done asking.", 20000)); await call("choose", "mode", "full");
    await call("change", "reopen", true); await check("settings can be changed", (await saved()).reopen === true); await call("change", "reopen", false);
    for (const [name, ...args] of [["change", "view", "detailed"], ["change", "phone", true], ["change", { devices: [] }], ["change", "zoom", 200], ["invoke", "set_admin", { on: true }], ["invoke", "engine_send", {}], ["constructor"], ["open", "nowhere"]]) await check(`${name} ${args.map((a) => JSON.stringify(a)).join(" ")} is refused`, !!(await call(name, ...args)).error);
    await check("the whole chat can be saved", /hello from the phone/.test((await call("invoke", "session_text", { id: v.chat, title: "x" })).value));
    same("a file of the interface comes", await fetch(url).then((r) => r.text()).then((t) => /<div id="root">/.test(t)), true); for (const path of ["/Cargo.toml", "/..%2f..%2fCargo.toml", "/C:/Windows/win.ini"]) await check("no file of the PC does", await fetch(url + path).then((r) => r.text()).then((t) => !t || /<div id="root">/.test(t)), path);
    const phone = () => js(`[...document.querySelectorAll(".settings .link code")][1]?.textContent ?? ""`), mine = "a1".repeat(24), knock = async (key = mine, mark = { "X-Tephra": "1" }) => fetch(`${at}/state?since=0`, { headers: { ...mark, Authorization: `Bearer ${key}` } }).then((r) => r.status, () => 0);
    same("no phone address at first", await phone(), ""); await flip("Phone too"); await until(`document.querySelectorAll(".settings .link code").length === 2`, 5000); await layout("phone");
    const at = await phone(); await check("a phone gets an address and port", /^http:\/\/[\d.]+:77\d\d$/.test(at), at); 
    same("a new device is not let in", await knock(), 401); await check("Tephra asks about it", await appears(".knock", 3000)); await layout("knock");
    const number = (key, page = 0) => fetch(`${at}/state?since=0&page=${page}`, { headers: { "X-Tephra": "1", Authorization: `Bearer ${key}` } }).then((r) => r.json()).then((r) => r.number), shown = await number(mine);
    const link = async (digits) => { await click(".knock .digits"); await type(digits); await sleep(150); };
    same("a page keeps its number while it waits", await number(mine), shown); const more = []; for (let p = 1; p < 6; p++) more.push(await number(mine, p)); await check("every opening gets another number", new Set([shown, ...more]).size > 4, more.join()); await number(mine); await sleep(200);
    await check("the PC does not show the number", !(await read(".knock")).includes(shown) && /^\d{3} \d{3}$/.test(shown), shown);
    same("nor may it give orders", await fetch(`${at}/do`, { method: "POST", body: '{"do":"new"}', headers: { "X-Tephra": "1", Authorization: `Bearer ${mine}` } }).then((r) => r.status), 401);
    await link(shown === "111 111" ? "222222" : "111111"); await check("a wrong number links nothing", /not the number/.test(await read(".knock")) && (await knock()) === 401); await link(shown.replace(" ", "")); await goes(".knock", 2000); same("the right one links it", await knock(), 200); same("another web page cannot use it", await knock(mine, {}), 403);
    same("another device is still out", await knock("b2".repeat(24)), 401); await appears(".knock", 3000); await click(".knock button=Don't link"); same("Don't link keeps it out", await knock("b2".repeat(24)), 401); await sleep(400); await check("and it is not asked about again", !(await has(".knock")));
    for (const bad of ["k", "function key() { [native code] }", "z".repeat(48)]) same("only a real key is taken", await knock(bad), 400);
    await reload(); await ready(); await sleep(500); same("it stays linked after a restart", await knock(), 200); await settings(); await click(".settings button=Remove"); await sleep(200); same("Remove shuts it out", await knock(), 401); await appears(".knock", 3000); const next = await number(mine); await check("with a number that was not used before", next !== shown, next); await link(shown); same("the used one is worth nothing", await knock(), 401); await link(next); same("and it can link again", await knock(), 200); const two = ["d4".repeat(24), "e5".repeat(24)], numbers = [await number(two[0]), await number(two[1])]; await appears(".knock", 3000); for (const n of numbers) await link(n); same("two devices link one after the other", [await knock(two[0]), await knock(two[1])].join(), "200,200");
     same("this PC's still works", (await ask("state?since=0")).status, 200);
    await flip("Phone too"); await until(`document.querySelectorAll(".settings .link code").length === 1`, 5000); await sleep(300); same("off shuts phones out", await knock(), 0); same("but not this PC", (await ask("state?since=0")).status, 200);
    await flip("Phone too"); await until(`document.querySelectorAll(".settings .link code").length === 2`, 5000); const told = await fetch(`${await phone()}/state?since=0&page=9`, { headers: { "X-Tephra": "1", Authorization: `Bearer ${"c3".repeat(24)}` } }).then((r) => r.json());
    await check("the device is told the time left", told.left > 110 && told.left <= 120, told.left); await appears(".knock", 3000); await check("and the PC counts down too", /^[12]:\d\d$/.test(await read(".knock .left span")), await read(".knock .left span")); await click(".knock button=Don't link"); await flip("Phone too"); await sleep(400);
    await reload(); await ready(); await check("the address survives a restart", await seen((x) => x.ready));
    await settings(); await appears(".settings .link code", 5000); await flip(); await sleep(700); await check("off means unreachable", await fetch(url).then(() => false, () => true)); await closePanel();
  },
  async tray() {
    await js(`localStorage.settings = JSON.stringify({ ...JSON.parse(localStorage.settings), remote: true, tray: true })`); await reload(); await ready(); await settings(); await appears(".settings .link code", 5000);
    // The address is read from this very window. Another Tephra must never get what is sent here.
    const url = await read(".settings .link code"); await closePanel(); const H = { "X-Tephra": "1" };
    const model = await fetch(`${url}/state?since=0`, { headers: H }).then((r) => r.json()).then((r) => r.parts.base.model); if (model !== "stand-in-30b") throw new Error(`${url} is not the test copy`);
    /** How a long answer reaches another device. */
    const stream = async () => {
      await fetch(`${url}/do`, { method: "POST", headers: H, body: '{"do":"new"}' }); await sleep(400);
      await fetch(`${url}/do`, { method: "POST", headers: H, body: '{"do":"send","text":"slow: 60"}' });
      let since = 0, run = "", last = 0, gap = 0, count = 0;
      for (const end = Date.now() + 15000; Date.now() < end; ) {
        const r = await fetch(`${url}/state?since=${since}&run=${run}`, { headers: H }).then((x) => x.json()); ({ version: since, run } = r);
        const text = Object.values(r.parts).find((v) => v?.type === "agentMessage")?.text; if (!text) continue;
        const now = Date.now(); if (last) gap = Math.max(gap, now - last); last = now; count++;
        if (text.includes("word59")) return { gap, count, done: true };
      }
      return { gap, count, done: false };
    };
    const open = await stream(); await check("an answer streams with the window open", open.done && open.gap < 600, JSON.stringify(open));
    await click('[aria-label="Close"]'); await sleep(1200); await check("closing leaves Tephra running", await fetch(`${url}/state?since=0`, { headers: H }).then((r) => r.ok, () => false));
    const hidden = await stream(); await check("and answers stream as fast in the tray", hidden.done && hidden.gap < 600 && hidden.count > open.count / 2, JSON.stringify({ open, hidden })); console.log("  open", JSON.stringify(open), "in the tray", JSON.stringify(hidden));
    if (args.includes("--long")) { await sleep(6.5 * 60_000); const late = await stream(); await check("also after minutes in the tray", late.done && late.gap < 600, JSON.stringify(late)); console.log("  after 6.5 minutes", JSON.stringify(late)); }
    const again = await w.second(); same("starting it again opens no second one", again, "exited 0");
    await js(`localStorage.settings = JSON.stringify({ address: "http://127.0.0.1:9911" })`); await reload(); await ready();
  },
  async asking() {
    await inProject(); await mode("Ask first");
    await say("ask: Write-Output yes"); await check("asks first", await appears(".ask", 20000));
    await check("shows the plain command", /Write-Output yes/.test(await read(".ask pre")) && !/powershell/i.test(await read(".ask pre")), await read(".ask pre"));
    await check("shows the reason", /May I run this/.test(await read(".ask")));
    await click("button.new"); await check("the list says it needs you", await has(".wait=needs you")); await click(".session .pick=ask: Write-Output yes");
    await layout("asking");
    await click(".ask button=Approve"); await idle(); same("approving runs it", await answer(), "Done asking.");
    await say("ask: Write-Output no"); await appears(".ask", 20000); await click(".ask button=Deny"); await idle(); await check("denying lets it go on", !(await has(".ask")) && !!(await answer()));
    await say("ask: Write-Output stop"); await appears(".ask", 20000); await click(".composer .stop"); await idle(); await check("Stop clears the question", await goes(".ask"));
  },
  async running() {
    await inProject(); await mode("Full");
    await say("slow: 200"); await check("Stop shows while it works", await appears(".composer .stop"));
    await check("text streams in", await until(`/word10/.test(document.querySelector(".content").innerText)`));
    await click(".composer .stop"); await check("Stop stops", await idle(4000)); const t = await read(".content"); await sleep(700); same("nothing more arrives", await read(".content"), t);
    await check("a stopped answer stays", /word5/.test(t), t.slice(-80));
    await say("slow: 60"); await appears(".composer .stop"); await say("after this", "Tab");
    await check("Tab queues", /after this/.test(await read(".queue")), await read(".queue"));
    await click(".queue .words"); await check("a queued message can be edited", (await js(`document.querySelector("textarea").value`)) === "after this" && !(await has(".queue")));
    await key("Tab"); await sleep(100); await say("second one", null); await click(".composer button=Queue");
    await check("two wait in order", (await js(`[...document.querySelectorAll(".queue .words")].map((e) => e.textContent).join()`)) === "after this,second one");
    await click('[aria-label="Remove from queue"]'); await check("one can be removed", (await js(`document.querySelectorAll(".queue li").length`)) === 1);
    await layout("queue");
    await until(`!document.querySelector(".queue")`, 15000); await idle(); same("the queued message runs next", await answer(), "You said: second one");
    await say("slow: 100"); await appears(".composer .stop"); await say("wait here", "Tab"); await key("Escape"); await idle();
    await check("Esc stops and keeps the queue", /wait here/.test(await read(".queue")) && /Send/.test(await read(".queue")), await read(".queue"));
    await click(".queue button=Send"); await idle(); same("Send runs it", await answer(), "You said: wait here");
    await say("steps: 3"); await sleep(2500); await say("also this"); await check("a steering message is not lost", await until(`/also this/.test(document.querySelector(".content").innerText)`, 3000)); await idle(30000);
    await check("nor shown twice", (await js(`document.querySelector(".content").innerText.split("also this").length - 1`)) <= 2, await read(".content"));
    await say("slow: 120"); await appears(".composer .stop"); await click("button.new"); await say("other session"); await idle(); same("two sessions run at once", await answer(), "You said: other session");
    await check("the other one still runs", await has(".session .working"));
    await click(".session:has(.working) .pick"); await check("switching back shows it live", await until(`/word\\d/.test([...document.querySelectorAll(".turn")].at(-1).innerText)`, 4000)); await idle(20000);
    await check("finishing elsewhere notifies", (await js(`window.__calls.filter((c) => c.name === "notify").length`)) > 0);
  },
  async errors() {
    await inProject();
    await say("bad: this model cannot do that"); await appears(".content .error", 20000);
    same("a refusal reads as a sentence", await read(".content .error"), "This model cannot do that.");
    await idle(); await say("hello again"); await idle(); same("the next message works", await answer(), "You said: hello again"); await check("and clears the error", !(await has(".content .error")));
    b.up = false; await say("anyone there"); await sleep(1500); await layout("offline");
    await check("offline is said plainly", await until(`!!document.querySelector(".content .error")`, 25000));
    const e = (await read(".content .error")) ?? ""; await check("without code or web addresses", !/[{}]|https?:|error sending/i.test(e), e);
    b.up = true; await idle(60000); await say("back now"); await idle(40000); same("works once Basalt is back", await answer(), "You said: back now");
    b.model = "other-7b"; await check("a new model is followed", await until(`document.querySelector(".model").textContent === "other-7b"`, 12000)); await ready(); await appears(".turn");
    await say("new model"); await idle(); same("and used", b.asked.at(-1).model, "other-7b");
    b.context = 65536; await check("a new context length is followed", await until(`/of 66k/.test(document.querySelector(".stats").innerText)`, 12000), await read(".stats"));
    await say("small now"); await idle(); await settings(); await check("and shown in Settings", /65,536/.test(await read(".settings .pair")), await read(".settings .pair"));
    b.context = 131072; b.model = "stand-in-30b"; await until(`document.querySelector(".model").textContent === "stand-in-30b"`, 12000); await closePanel();
  },
  async sessions() {
    await click("button.new"); await say("chat without folder"); await idle();
    await check("a chat goes under Chats", await has("nav h2 span=Chats"));
    await click(".session.on .pick", 2); await check("double click renames", await appears(".session input"));
    await key("Escape"); same("Esc keeps the name", await read(".session.on .pick"), "chat without folder");
    await act("Rename"); await enter(".session input", "New name"); same("Enter saves the name", await read(".session.on .pick"), "New name");
    await act("Rename"); await enter(".session input", "", "Enter"); same("an empty name is not taken", await read(".session.on .pick"), "New name");
    await enter(".find", "new na", null); same("search finds it", await js(`document.querySelectorAll(".session").length`), 1);
    await enter(".find", "zzz", null); await check("search says when nothing matches", await has(".none=No sessions match.")); await enter(".find", "", null);
    await reload(); await ready(); await check("the name is kept", await appears(".session .pick=New name", 3000));
    await js(`window.__dialog = ${JSON.stringify(path.join(project, "out.md"))}`); await click(".session .pick=New name"); await act("Export"); await sleep(500);
    await check("export writes the session", fs.existsSync(path.join(project, "out.md")) && /chat without folder/.test(fs.readFileSync(path.join(project, "out.md"), "utf8")));
    await click(".session .pick=New name"); await appears(".turn"); await act("Delete"); await layout("delete"); await click(".sure button=Keep"); await check("Keep keeps it", await has(".session .pick=New name"));
    await act("Delete"); await click(".sure button=Delete"); await check("Delete removes it", await goes(".session .pick=New name", 3000)); await check("and shows the start screen", await has("h1[aria-label=Tephra]"));
    await key("n", CTRL); await check("Ctrl+N takes the cursor to the box", await js(`document.activeElement.tagName === "TEXTAREA"`));
    await key(",", CTRL); await check("Ctrl+, opens Settings", await has(".settings")); await key(",", CTRL); await check("and closes it", !(await has(".settings")));
    await js(`window.__dialog = null`); await click("[data-dock-surface=tray] button"); await check("cancelling the folder picker changes nothing", await has("h1[aria-label=Tephra]"));
    await say("a chat to keep"); await idle(); const keep = await read(".session.on .pick");
    await act("Pin"); await check("a pinned chat is at the top", await until(`document.querySelector("nav h2")?.innerText === "Pinned" && !!document.querySelector("nav section .session.on")`, 2000)); await layout("pinned");
    await js(`localStorage.settings = JSON.stringify({ ...JSON.parse(localStorage.settings ?? "{}"), reopen: true })`); await reload(); await ready();
    await check("the last chat opens at launch", await appears(".session.on .pick=" + keep, 5000) && await appears(".turn", 5000)); await same("still pinned", await js(`document.querySelector("nav h2")?.innerText`), "Pinned");
    await act("Archive"); await check("archiving shows the start screen", await has("h1[aria-label=Tephra]")); await check("and folds the chat away", !(await has(".session .pick=" + keep)) && await has("nav h2 button=Archived")); await layout("archived");
    await click("nav h2 button=Archived"); await click(".session .pick=" + keep); await appears(".turn"); await check("an archived chat still opens", await has(".turn"));
    await act("Bring back"); await check("and comes back", !(await has("nav h2 button=Archived")) && await has(".session .pick=" + keep));
    await act("Archive"); await click(".session .pick=" + keep); await say("go on"); await idle(); await check("writing in it brings it back too", !(await has("nav h2 button=Archived")));
    await js(`localStorage.settings = JSON.stringify({ ...JSON.parse(localStorage.settings ?? "{}"), reopen: false })`); await reload(); await ready(); await check("without the switch the start screen shows", await has("h1[aria-label=Tephra]"));
  },
  async box() {
    await inProject();
    await say("look at @lav", null); await check("@ finds files", await appears(".files-found [role=option]"), await read(".files-found")); await key("Enter");
    await check("a name with a space is quoted", /@?"src[\\/]lava flow\.js" $/.test(await js(`document.querySelector("textarea").value`)), await js(`document.querySelector("textarea").value`));
    await enter("textarea", "@zzzz", null); await check("@ says when nothing matches", await until(`document.querySelector(".files-found")?.innerText === "No matching files"`, 3000)); await key("Escape"); await check("Esc closes the list", !(await has(".files-found"))); await enter("textarea", "", null);
    const paste = (kind) => js(`(async () => { const c = document.createElement("canvas"); c.width = 3000; c.height = 40; c.getContext("2d").fillRect(0, 0, 9, 9); const f = new File([await new Promise((r) => c.toBlob(r, "${kind}"))], "a", { type: "${kind}" }); const d = new DataTransfer(); d.items.add(f); document.querySelector("textarea").dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); })()`);
    await paste("image/png"); await check("a pasted image shows", await appears(".images img", 4000)); await click(".images button"); await check("and can be removed", !(await has(".images img")));
    await paste("image/webp"); await appears(".images img", 4000); await say("what is this"); await idle();
    await check("it is sent in a format models read", JSON.stringify(b.asked.at(-1).input).includes("data:image/jpeg")); await check("and shows in the chat", await has(".user img"));
    b.images = false; b.model = "blind-7b"; await until(`document.querySelector(".model").textContent === "blind-7b"`, 12000); await ready(); await paste("image/png"); await check("a model without eyes is explained", await appears(".composer .note=The loaded model cannot see images.", 3000)); await type("a"); await check("the note goes away", await goes(".composer .note", 1500)); await enter("textarea", "", null);
    b.images = true; b.model = "stand-in-30b"; await until(`document.querySelector(".model").textContent === "stand-in-30b"`, 12000); await ready();
    await click('[aria-label="Permissions"]'); await layout("permissions menu");
    await check("menu choices have room", await js(`(() => { const o = [...document.querySelectorAll("[role=option]")].map((e) => [e.getBoundingClientRect(), e.querySelector(".choice").getBoundingClientRect()]); return o.length === 3 && o.every(([a, b], i) => b.top - a.top >= 7 && a.bottom - b.bottom >= 7 && (!i || a.top >= o[i - 1][0].bottom)); })()`));
    await key("ArrowDown"); await key("Escape"); await check("Esc closes a menu", !(await has("[data-component=menu-v2-content]"))); await click('[aria-label="Reasoning effort"]'); await key("ArrowUp"); await key("Enter"); await check("a menu works from the keyboard", /low/.test(await read('[aria-label="Reasoning effort"]')), await read('[aria-label="Reasoning effort"]'));
    await click('[aria-label="Permissions"]'); await click(".titlebar .name"); await check("a click elsewhere closes a menu", !(await has("[data-component=menu-v2-content]")));
    await say("keep this draft", null); await click(".session .pick"); await click("button.new"); await check("a draft survives switching sessions", (await js(`document.querySelector("textarea").value`)) === "keep this draft"); await enter("textarea", "", null);
  },
  async settings() {
    await inProject(); await say("hi there"); await idle(); await settings();
    const count = await js(`document.querySelectorAll("[role=switch]").length`), was = JSON.stringify(await saved());
    for (let i = 0; i < count; i++) { const on = () => js(`document.querySelectorAll("[role=switch]")[${i}].checked`), name = await js(`document.querySelectorAll("[role=switch]")[${i}].closest(".setting").innerText.split("\\n")[0]`), first = await on();
      if (name === "Run as administrator") continue; // it would start Tephra again, out of the test's reach
      await js(`document.querySelectorAll("[data-slot=switch-control]")[${i}].setAttribute("data-t", ${i})`); await click(`[data-t="${i}"]`); await check(`${name} switches`, (await on()) !== first); await layout(`${name} switched`); await click(`[data-t="${i}"]`); await check(`${name} switches back`, (await on()) === first); }
    await check("switching back restores everything", JSON.stringify({ ...(await saved()), ...JSON.parse(was) }) === JSON.stringify(await saved()), JSON.stringify(await saved()));
    const P = "Compact at percent of context", T = "Compact at tokens", line = () => js(`parseFloat(document.querySelector(".limit-bar span").style.left)`);
    await click(".settings button=Default").catch(() => {});
    same("compaction starts at 90%", await value(P), "90");
    for (const [box, typed, percent, tokens] of [[P, "50", "50", "65,536"], [P, "50%", "50", "65,536"], [T, "100,000", "76.3", "100,000"], [T, "999999", "90", "117,964"], [P, "100", "90", "117,964"], [P, "0", "12.2", "16,000"], [T, "abc", "12.2", "16,000"], [T, "-5", "12.2", "16,000"], [T, "", "12.2", "16,000"], [T, "1e5", "76.3", "100,000"]]) {
      await enter(`[aria-label="${box}"]`, typed); const got = `${await value(P)} ${await value(T)}`; await check(`typing "${typed}" in ${box}`, got === `${percent} ${tokens}`, got); await check("the line follows", Math.abs((await line()) - Number(percent)) < 0.1, await line());
    }
    await enter(`[aria-label="${T}"]`, "60000"); await enter(`[aria-label="${T}"]`, "7", null); await sleep(5000); await type("0000"); await key("Enter"); same("typing survives Codex restarting", await value(T), "70,000");
    await enter(`[aria-label="${T}"]`, "90000", "Tab"); same("leaving the box takes the number", await value(T), "90,000");
    await sleep(3500); await ready(); await check("Codex is told", /model_auto_compact_token_limit = 90000/.test(fs.readFileSync(path.join(w.data, "codex/config.toml"), "utf8")));
    await click(".settings button=Default"); same("Default goes back", await value(P), "90"); await check("Default turns off", await js(`[...document.querySelectorAll(".settings button")].find((x) => x.textContent === "Default").disabled`));
    for (const [typed, want] of [["80", "80"], ["500", "100"], ["-1", "100"], ["abc", "100"], ["0", "0"], ["50", "50"]]) { await enter('[aria-label="Background brightness percent"]', typed); same(`brightness ${typed}`, await value("Background brightness percent"), want); same("the slider agrees", await value("Background brightness"), want); }
    for (const [typed, want] of [["120", "120"], ["999", "200"], ["10", "70"], ["100", "100"]]) { await enter('[aria-label="Text size"]', typed); await sleep(250); same(`text size ${typed}`, await value("Text size"), want); if (typed !== "10") await layout(`text ${want}%`); }
    await reload(); await ready(); await settings(); same("settings are kept", await value("Text size"), "100");
    await check("the context length row never shows code", !/[{}]|undefined|NaN/.test(await read(".settings")));
    await js(`localStorage.settings = JSON.stringify({ ...JSON.parse(localStorage.settings), view: "detailed", zoom: 130, checker: true, reopen: true, remote: true, compactBy: "percent", compactAt: 50, pinned: ["kept"], bar: { speed: false } })`); await reload(); await ready(); await settings();
    await click(".settings button=Restore"); await layout("restore"); await click(".settings button=Cancel"); same("Cancel changes nothing", (await saved()).zoom, 130); await click(".settings button=Restore"); await click(".settings button=Restore"); await sleep(1500);
    const back = await saved(); same("restoring puts everything back", JSON.stringify([back.view, back.zoom, back.checker, back.reopen, back.remote, back.compactBy, back.bar.speed, back.address, back.computer]), JSON.stringify(["folded", 100, false, false, false, "", true, "", false])); same("but the pinned chats stay", back.pinned[0], "kept"); same("and permissions ask again", await js("localStorage.mode"), "ask");
    await js(`localStorage.settings = JSON.stringify({ address: "http://127.0.0.1:9911" })`); await reload(); await ready();
  },
  async context() {
    const held = async () => (await read(".stats")).match(/(\S+) of 131k/)?.[1];
    await inProject(); same("a new session shows an empty context", await held(), "0"); await mode("Full"); await say("run: Write-Output deep"); await idle(40000); await say("and more"); await idle();
    const full = await held(); await check("the context figure counts", /^[1-9]/.test(full ?? ""), full); const name = await read(".session.on .pick");
    await reload(); await ready(); same("the start screen shows an empty context", await held(), "0");
    await click(".session .pick=" + name); await until(`/[1-9]\\S* of 131k/.test(document.querySelector(".stats").innerText)`, 5000); same("a reopened session shows its last size", await held(), full);
    // The bar under the message box, with a long model name, beside a sidebar and with a panel open.
    const cut = () => js(`(() => { const m = document.querySelector(".model"), kept = m.textContent; m.textContent = "muse-glimmer-1.5-30b-abliterated-nvfp4"; const r = m.scrollWidth - m.clientWidth, t = m.parentElement, w = t.offsetWidth + "px wide, " + r + "px cut"; m.textContent = kept; return r > 1 ? w : ""; })()`);
    same("a long model name fits", await cut(), ""); await click('[aria-label="Settings"]'); same("and beside an open panel", await cut(), ""); await closePanel();
    // The four figures at their longest, in a sidebar of every width.
    same("four figures fit at every width", await js(`(async () => { const app = document.querySelector(".app"), was = app.style.getPropertyValue("--side"), bar = document.querySelector(".stats"), kept = bar.innerHTML, bad = [];
      bar.innerHTML = "<span><b>1234</b> tok/s</span><span><b>99.9%</b> cached</span><span><b>128.4k</b> of 262k</span><span class=right><b>12.3k</b> prefill</span>";
      for (let w = 200; w <= 480; w += 10) { app.style.setProperty("--side", w + "px"); await new Promise(requestAnimationFrame);
        const box = bar.getBoundingClientRect(), k = [...bar.children].map((e) => e.getBoundingClientRect());
        if (k.some((r) => r.right > box.right + 1) || k[0].right + 6 > k[1].left || k[2].right + 6 > k[3].left || k[0].top !== k[1].top || k[2].top !== k[3].top) bad.push(w); }
      app.style.setProperty("--side", was); bar.innerHTML = kept; return bad.join(" "); })()`), "");
    await click(".stats"); await check("the numbers open Context", await has(".side-panel [role=tab][aria-selected=true]=Context")); await check("it reads the session", await appears(".context h3=In the context", 8000));
    same("a bar for each request", await js(`document.querySelectorAll(".bars button").length`), 3); await layout("context");
    await check("no broken numbers", !/NaN|undefined|Infinity|null/.test(await read(".context")), await read(".context"));
    await click('[aria-label^="Request 1,"]'); await check("a request can be picked", await has(".note=Showing request 1.")); await click(".more=Back to now"); await check("and let go", !(await has(".note=Showing request")));
    for (let k = 0; k < 7; k++) { await js(`document.querySelectorAll(".kind > [data-slot=collapsible-trigger]")[${k}].click()`); await sleep(60); } await check("every kind opens", (await js(`document.querySelectorAll(".kind[data-expanded]").length`)) === 7);
    await js(`document.querySelector(".kind .part [data-slot=collapsible-trigger]").click()`); await check("a part shows its text", await until(`(document.querySelector(".kind .part .output")?.innerText.length ?? 0) > 20 && document.querySelector(".kind .part .output").innerText !== "Reading…"`));
    await click(".stats"); await check("the numbers close it", !(await has(".context"))); await click('[aria-label="All sessions"]'); await check("the bars open All sessions", await has(".side-panel [role=tab][aria-selected=true]=All sessions")); await appears(".days"); await layout("all sessions");
    if (!(await has(".bars.days"))) await click('[aria-label="All sessions"]'); await appears(".bars.days", 5000); const said = () => read(".readout"), now = await said(), day = (n) => `.bars.days button:nth-child(${n})`;
    await js(`document.querySelectorAll(".bars.days button")[4].click()`); await sleep(150); const picked = await said(); await check("a day that is clicked shows", picked !== now, picked); await hover(".readout"); await sleep(200); same("and stays when the mouse leaves", await said(), picked); await check("it is marked", await has(day(5) + ".on"));
    await js(`document.querySelectorAll(".bars.days button")[4].click()`); await sleep(150); same("another click lets it go", await said(), now);
    await check("today is counted", !/: 0 read/.test(await read(".days + .readout")), await read(".days + .readout")); await click(".side-panel [role=tab]=Context"); await check("tabs switch", await appears(".kind")); await closePanel(); await check("the cross closes", !(await has(".side-panel")));
  },
  async compacting() {
    await inProject(); await mode("Full"); await say("run: 'x' * 9000"); await idle(40000); await say("more: " + "words ".repeat(300)); await idle(); await settings();
    await click(".settings button=Compact now"); await check("Compact now says what it does", await appears(".what=Making room for more", 4000)); await idle(); await sleep(300);
    const sum = b.asked.at(-1), work = b.asked.findLast((q) => q !== sum && q.prompt_cache_key === sum.prompt_cache_key);
    await check("compaction starts like the session, so the cache holds", JSON.stringify([sum.instructions, sum.tools]) === JSON.stringify([work?.instructions, work?.tools]) && JSON.stringify(sum.input).startsWith(JSON.stringify(work.input).slice(0, -1)));
    await check("no error", !(await has(".content .error")), await read(".content .error")); await check("the answer above stays", /You said: more|more:/.test(await read(".content"))); await closePanel();
    await say("after compacting"); await idle(); same("work goes on after it", await answer(), "You said: after compacting");
    for (const c of "yzw") { await say(`run: '${c}' * 30000`); await idle(40000); } const size = Math.round(Math.max(...b.asked.slice(-6).map((q) => JSON.stringify(q.input).length)) / 4), before = b.asked.length; b.refuse = Math.round(size * 0.75);
    await settings(); await click(".settings button=Compact now"); await sleep(500); await idle(30000); const tries = b.asked.length - before; b.refuse = 0;
    await check("an oversized session compacts within three tries", tries >= 2 && tries <= 3 && !(await has(".content .error")), `${tries} tries, ${await read(".content .error")}`); await closePanel();
    await say("still here"); await idle(); same("and goes on", await answer(), "You said: still here");
  },
  /** Runs only when named, since it downloads the real voice model. */
  async voice() {
    const box = () => js(`document.querySelector("textarea").value`), mic = ".composer .mic";
    await click(mic); await check("the first use offers the download", await appears(".hint=528 MB")); await layout("voice offer");
    await click(".go button=Get it"); await check("the download counts up", await until(`/Getting voice: [1-9]/.test(document.querySelector(".hint")?.innerText)`, 30000)); await layout("voice download");
    await check("and finishes", await until(`!document.querySelector(".hint")`, 400000), await read(".composer .note"));
    await click(mic); await check("it listens without a browser question", await appears(".hint=Listening", 5000), await read(".composer .note")); await layout("listening"); await sleep(7000);
    await check("words appear while you speak", /refactor/i.test(await box()), await box()); const t = Date.now(); await click(mic); await until(`!document.querySelector(".hint")`, 20000); const said = await box(); console.log(`  heard in ${Date.now() - t} ms: ${said}`);
    await check("the words land in the box", /refactor the use effect hook in app\.tsx/i.test(said), said); await check("nothing is sent", !(await has(".user")));
    await enter("textarea", "First:", null); await key("m", CTRL); await appears(".hint=Listening", 5000); await sleep(3000); await key("Enter"); await until(`!document.querySelector(".hint")`, 20000); await check("Ctrl+M and Enter work, with a space between", /^First: \S/.test(await box()), await box());
    await enter("textarea", "Keep", null); await key("m", CTRL); await appears(".hint=Listening", 5000); await sleep(1500); await key("Escape"); await sleep(1500); same("Esc throws it away", await box(), "Keep"); await check("and lets the mic go", !(await has(".hint")));
    await enter("textarea", "", null);
  },
  async sizes() {
    await inProject(); await say("show markdown please"); await idle();
    for (const [x, y] of [[640, 480], [800, 600], [1050, 700], [1920, 1000]]) {
      await w.cmd("Emulation.setDeviceMetricsOverride", { width: x, height: y, deviceScaleFactor: 1, mobile: false }); await sleep(200); await layout(`${x} wide`);
      for (const tab of ["Settings", "Context", "All sessions"]) { await settings(tab); await sleep(250); await layout(`${x} wide, ${tab}`); }
      await closePanel(); await click("button.new"); await layout(`${x} wide, start`); await click(".session .pick");
    }
    await w.cmd("Emulation.clearDeviceMetricsOverride");
    await click('[aria-label="Maximize"]').catch(() => {}); await check("maximize turns into restore", await appears('[aria-label="Restore"]', 2000)); await click('[aria-label="Restore"]').catch(() => {}); await check("and back", await appears('[aria-label="Maximize"]', 2000));
  },
};

const t0 = Date.now();
if (args.includes("--build")) build();
for (const d of [w.data, w.local]) fs.rmSync(d, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
await new Promise((r) => server.listen(9911, "127.0.0.1", r));
try {
  let hears = "";
  if (only.includes("voice")) {
    hears = path.join(w.root, "src-tauri/target/said.wav");
    execFileSync("powershell.exe", ["-NoProfile", "-Command", `Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.SetOutputToWaveFile('${hears}'); $s.Speak('Refactor the use effect hook in app dot T S X so it does not re-render twice.'); $s.Dispose()`]);
  }
  await w.launch(hears); await appears("aside", 15000); await reload();
  if (only.length && !only.includes("start")) { await js(`localStorage.settings = JSON.stringify({ address: "http://127.0.0.1:9911" })`); await reload(); await ready(); }
  for (const [name, run] of Object.entries(parts)) {
    if (only.length ? !only.includes(name) : name === "voice" || name === "tray") continue;
    if (name !== "start" && !(await saved()).address?.includes("9911")) throw new Error("Not on the pretend Basalt, so the test stops here.");
    part = name; const t = Date.now(), errors = pageErrors.length;
    try { await run(); } catch (e) { await check("ran to the end", false, e.message); await closePanel().catch(() => {}); Object.assign(b, { up: true, refuse: 0, images: true, context: 131072, model: "stand-in-30b" }); }
    await check("no page errors", pageErrors.length === errors, pageErrors.slice(errors).join(" | "));
    console.log(`${name} ${((Date.now() - t) / 1000).toFixed(0)}s`);
  }
} finally {
  await w.quit(); fs.rmSync(path.join(w.local, "voice"), { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); server.close(); server.closeAllConnections();
  fs.rmSync(project, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}
console.log(`\n${passed} passed, ${failures.length} failed in ${((Date.now() - t0) / 1000).toFixed(0)}s`);
for (const f of failures) console.log(" -", f);
process.exit(failures.length ? 1 : 0);
