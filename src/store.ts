import { far, here, invoke, WEB } from "./bridge";
import { batch, createSignal } from "solid-js";
import { createStore, produce } from "solid-js/store";
import { CHECKER, checkPrompt, fixPrompt, readVerdict, VERDICT, type Verdict } from "./checker";
import { atEase, beAlone, beganAlone, handless, harmless, holdUp, inside, isAlone, join, noMore, runner, stays } from "./alone";
import { describe, plainCommand } from "./command";
import * as engine from "./engine";
import { type Attached, parted, place, withFiles } from "./attach";
import { save as pickPlace } from "@tauri-apps/plugin-dialog";
import { notify } from "./notify";
import { onScreen } from "./computer";
import { isThere, lookAt, remember, where } from "./folders";
import { isOpen, jobAfter, type Point } from "./plan";
import { wentOf } from "./did";
import { heardDone } from "./lessons";
import { kept, refreshKept } from "./kept";
import { change, compactLimit, settings } from "./settings";
import { outcome } from "./echo";
import { say } from "./speak";
import { hint, unhinted } from "./hints";
import { forgetWork, keepWork, readTrail, reminder, unreminded, whereIn } from "./trail";
import { keepWishes, openAfter, readWishes, wishesIn } from "./wish";

export type Mode = "ask" | "auto" | "full";
/** A new user starts with Auto. Whoever used Tephra before it was the default and never chose keeps Ask first. */
localStorage.mode ??= localStorage.models ? "ask" : "auto";
export type Item = { id: string; type: string; [key: string]: any };
export type Approval = { id: number | string; kind: "command" | "file" | "computer"; threadId: string; itemId: string; reason?: string; command?: string; tool?: string; args?: any };
/** A message waiting for the current work to finish. */
export type Queued = { id: number; text: string; images: string[]; files: Attached[] };
export type Session = {
  id: string; title: string; cwd: string; updated: number; loaded: boolean;
  turn: string | null; items: Item[]; plan: Point[];
  tokens: number; window: number; error: string; checking: boolean; queue: Queued[]; checkTokens: number;
  /** Replaced by a session that went back a step, and kept only until that one gets a message. */
  hidden?: boolean;
  /** When the work under way began, for the clock while no step has told its own time. */
  began?: number;
  /** The job its list belongs to. It stays the same over messages, summaries and restarts, until the list is done or dropped. */
  job?: string;
  /** Basalt or Codex broke off the work on the list, not the user. And that it goes on by itself in a moment (jobs.ts). */
  broke?: boolean; goesOn?: boolean;
  /** What the user wants later, until it is done or forgotten (wish.ts). */
  wishes?: string[];
  /** Its folder is gone, and where that is now, if it only got another name. */
  missing?: { now: string | null } | null;
};

export const [state, set] = createStore({
  phase: "waiting" as "waiting" | "ready" | "stopped",
  message: "",
  models: [] as any[],
  model: "",
  effort: localStorage.effort ?? "",
  mode: localStorage.mode as Mode,
  /** Folder for the next session, if the user wants one. */
  folder: "",
  chats: "",
  /** Goes up each time a new session is asked for, so the message box takes the cursor. */
  fresh: 0,
  sessions: {} as Record<string, Session>,
  active: null as string | null,
  approvals: [] as Approval[],
  /** Goes into the message box: a message that is edited again. */
  draft: null as { text: string; images: string[]; files: Attached[] } | null,
  /** Speed of the prompt just read, shown until Basalt lists that request as finished. */
  prefilled: Number(localStorage.prefilled) || 0,
  /** The prompt Basalt is reading at this moment, or null. */
  reading: null as { done: number | null; total: number; speed: number } | null,
  /** A setting Codex reads only at its start has changed. */
  restart: false,
  speed: { tokS: 0, cache: 0, ...JSON.parse(localStorage.speed ?? "{}"), state: "" } as { tokS: number; cache: number; state: string },
  basalt: { requests: [] as Request[], gpu: null as any, totals: null as any },
});

export const current = () => (state.active ? state.sessions[state.active] : undefined);
export const currentModel = () => state.models.find((m) => m.id === state.model);

export const keyOf = (path: string) => path.replace(/^\\\\\?\\/, "").replace(/[\\/]+$/, "").toLowerCase();
/** True for sessions that were started without a folder. */
export const isChat = (path: string) => !!state.chats && keyOf(path).startsWith(`${keyOf(state.chats)}\\`);

function newSessionHere(folder = "") {
  set({ active: null, folder, fresh: state.fresh + 1 });
}

function chooseHere(key: "effort" | "mode", value: string) {
  localStorage[key] = value;
  set(key, value as any);
}

const blank = (id: string, cwd: string): Session => ({
  id, cwd, title: "New chat", updated: Date.now() / 1000, loaded: false,
  turn: null, items: [], plan: [], tokens: 0, window: 0, error: "", checking: false, queue: [], checkTokens: 0,
});

// Streamed text is collected and applied once per frame, so a fast model never floods the window.
const pending = new Map<string, { thread: string; item: string; field: string; text: string }>();
let frame = 0, late = 0;

function flush() {
  cancelAnimationFrame(frame);
  clearTimeout(late);
  frame = late = 0;
  if (!pending.size) return;
  const parts = [...pending.values()];
  pending.clear();
  batch(() => {
    for (const p of parts)
      set("sessions", p.thread, "items", (i) => i.id === p.item, p.field, (old: string) => (old ?? "") + p.text);
  });
}

function append(p: any, field: string) {
  if (!state.sessions[p.threadId]) return;
  const key = `${p.itemId}/${field}`;
  const have = pending.get(key);
  if (have) have.text += p.delta;
  else pending.set(key, { thread: p.threadId, item: p.itemId, field, text: p.delta });
  // A window that is hidden or in the tray gets no frames, and does not always know it. A timer does it there.
  if (!frame && !late) { frame = requestAnimationFrame(flush); late = window.setTimeout(flush, 100); }
}

/** Reasoning arrives as text pieces; keep it as one string like every other streamed field. */
function normal(item: Item): Item {
  if (item.type === "reasoning") return { ...item, text: [...(item.summary ?? []), ...(item.content ?? [])].join("\n") };
  // Every look at the screen comes with its picture, which only the model needs.
  if (item.type === "mcpToolCall" && item.server === "computer") return { ...item, result: null, went: wentOf(item) };
  return { ...item };
}

function putItem(thread: string, raw: Item) {
  flush();
  const item = normal(raw);
  set("sessions", thread, "items", produce((items: Item[]) => {
    let i = items.findIndex((x) => x.id === item.id);
    // The engine's copy of a prompt replaces the one shown the moment Send was pressed.
    if (i < 0 && item.type === "userMessage") i = items.findIndex((x) => x.local);
    if (i < 0) items.push(item);
    else {
      if (item.type === "reasoning" && !item.text) item.text = items[i].text;
      Object.assign(items[i], item, { local: false });
    }
  }));
}

export const setWishes = (id: string, wishes: string[]) => { set("sessions", id, "wishes", wishes); keepWishes(localStorage, id, wishes); };
/** Takes note of what the user wants later, once the model has the message. A task that runs while nobody is there has no such wishes. */
function noteWishes(id: string, item: Item, turn: string) {
  if (item.type !== "userMessage" || isAlone(id) || isFix(item)) return;
  const s = state.sessions[id], during = s.items.some((i) => isPrompt(i) && i.turnId === turn && i.id !== item.id), old = s.wishes ?? [];
  const more = wishesIn(saidIn(item).words, during).filter((w) => !old.includes(w));
  if (more.length) setWishes(id, [...old, ...more]);
}
/** Writes down what was done in a window, so that it can be taken up again (trail.ts). A task that runs while nobody is there is not among it. */
function noteWork(id: string, turn: string, whole: boolean) {
  const s = state.sessions[id], mine = s.items.filter((i) => i.turnId === turn), ask = mine.filter((i) => isPrompt(i) && !isFix(i)).map((i) => saidIn(i).words).filter(Boolean).join(" / ");
  const where = mine.flatMap((i) => (i.type === "mcpToolCall" && i.server === "computer" && i.status === "completed" ? [whereIn(JSON.stringify(i.result?.content ?? ""))] : [])).findLast((w) => w && w !== "Tephra");
  if (!ask || !where || isAlone(id)) return;
  keepWork(localStorage, { chat: id, title: s.title, at: Date.now(), ask, where, last: String(mine.findLast((i) => i.type === "agentMessage")?.text ?? ""), left: s.plan.filter((q) => q.status !== "completed").map((q) => q.step), whole: whole && !isOpen(s.plan) });
}
/** Lets go of the wishes that a turn has settled. */
function settleWishes(id: string, turn: string, completed: boolean) {
  const { wishes = [], items, plan } = state.sessions[id];
  if (!wishes.length) return;
  const steps = items.filter((i) => i.turnId === turn).map((i) => ({ type: i.type, text: isPrompt(i) ? saidIn(i).words : i.text ?? "" }));
  const left = openAfter(wishes, steps, completed, plan.filter((q) => q.status === "completed").map((q) => q.step));
  if (left.length < wishes.length) setWishes(id, left);
}

/** What a session is without its engine. A job that was cut off is not one that the user stopped. */
const cutOff = (s: Session) => ({ turn: null, loaded: false, ...(s.turn && isOpen(s.plan) ? { broke: true } : {}) });

function onEvent(method: string, p: any, id?: number | string) {
  if (id !== undefined) return onRequest(method, p, id);
  if (method === "tephra/engineStopped") {
    reading = false;
    set({ phase: "stopped", message: "Codex stopped. Reconnecting…", approvals: [] });
    for (const s of Object.values(state.sessions)) set("sessions", s.id, cutOff(s));
    for (const c of checks.values()) c.done("");
    return void setTimeout(connect, 1500);
  }
  if (method === "tephra/kept") return void refreshKept();
  if (method === "serverRequest/resolved") return set("approvals", (a) => a.filter((x) => x.id !== p.requestId));
  if (method === "mcpServer/startupStatus/updated" && p.name === "computer") {
    if (p.status === "starting") starting.add(p.threadId);
    else { hands.set(p.threadId, p.status === "ready"); for (const f of waitingForHands.splice(0)) f(); }
    return;
  }
  const t = p?.threadId;
  // A homemade way to the screen ends the turn, in every kind of session. The model gets no second try.
  if (method === "hook/completed" && p.run.status === "blocked" && p.run.entries.some((e: any) => e.text.startsWith("Refused by Tephra"))) {
    if (p.turnId) engine.request("turn/interrupt", { threadId: t, turnId: p.turnId }).catch(() => {});
    if (state.sessions[t]) set("sessions", t, "error", "Stopped: the model tried to use the screen without NOCA.");
    return;
  }
  const c = checks.get(t);
  if (c) {
    if (method === "turn/started") c.turn = p.turn.id;
    if (method === "item/completed" && p.item.type === "agentMessage") c.text = p.item.text;
    if (method === "thread/tokenUsage/updated") {
      const owner = [...running].find(([, thread]) => thread === t)?.[0];
      if (owner && state.sessions[owner]) set("sessions", owner, "checkTokens", (n) => n + p.tokenUsage.last.totalTokens);
    }
    if (method === "turn/completed") c.done(p.turn.status === "completed" ? c.text : "");
    return;
  }
  if (!t || !state.sessions[t]) return;
  switch (method) {
    case "turn/started":
      return set("sessions", t, (s) => ({ turn: p.turn.id, error: "", plan: isOpen(s.plan) ? s.plan : [], broke: false, goesOn: false, began: Date.now() }));
    case "turn/completed":
      flush();
      if (told.has(t)) { aloudHere(t, told.get(t)!); told.delete(t); }
      set("sessions", t, { turn: null, updated: Date.now() / 1000, error: p.turn.error ? sentence(p.turn.error) : "" });
      if (p.turn.status === "interrupted") set("sessions", t, "items", (i) => i.turnId === p.turn.id, "stopped", true);
      // What was added to the work but not read before it ended never reached the model.
      if (p.turn.status !== "completed") set("sessions", t, "items", (i) => !!i.local && !!i.steers, { local: false, failed: true });
      settleWishes(t, p.turn.id, p.turn.status === "completed");
      noteWork(t, p.turn.id, p.turn.status === "completed");
      if (compacting.delete(t)) return drain(t);
      if (p.turn.status === "failed" && isOpen(state.sessions[t].plan)) set("sessions", t, "broke", true);
      if (p.turn.status !== "completed" && compactLater.delete(t)) compactNowHere(t);
      if (p.turn.status === "completed") check(t).then((settled) => {
        if (!settled || !state.sessions[t]) return;
        if (!state.sessions[t].queue.length) finished(t);
        drain(t);
      });
      else if (p.turn.status === "failed") notify(t, `Stopped: ${state.sessions[t].title}`, p.turn.error ? sentence(p.turn.error) : "Something went wrong.");
      return;
    case "turn/diff/updated":
      return void diffs.set(t, p.diff);
    case "item/completed":
      if (p.item.type === "agentMessage") { const before = told.get(t); if (before) aloudHere(t, before); told.set(t, p.item.text ?? ""); }
    // falls through
    case "item/started":
      // What was said before a step was no answer yet.
      if (!["agentMessage", "reasoning"].includes(p.item.type) && told.has(t)) { aloudHere(t, outcome(told.get(t)!)); told.delete(t); }
      putItem(t, { ...p.item, turnId: p.turnId });
      return noteWishes(t, p.item, p.turnId);
    case "item/agentMessage/delta":
    case "item/plan/delta":
    case "item/reasoning/textDelta":
    case "item/reasoning/summaryTextDelta":
      return append(p, "text");
    case "item/commandExecution/outputDelta":
      return append(p, "aggregatedOutput");
    case "item/fileChange/patchUpdated":
      return set("sessions", t, "items", (i) => i.id === p.itemId, "changes", p.changes);
    case "turn/plan/updated":
      set("sessions", t, (s) => ({ plan: p.plan, job: jobAfter(s, p.plan, p.turnId) }));
      return void invoke("job_keep", { id: t, job: state.sessions[t].job, plan: p.plan }).catch((e) => console.warn(e));
    case "thread/tokenUsage/updated":
      return set("sessions", t, { tokens: p.tokenUsage.last.totalTokens, window: p.tokenUsage.modelContextWindow ?? 0 });
    case "thread/name/updated":
      return p.threadName && set("sessions", t, "title", p.threadName);
    case "error":
      return set("sessions", t, "error", p.willRetry ? `${sentence(p.error)} Retrying…` : sentence(p.error));
  }
}

/** The last words of the model in each chat that are not read yet: an answer if nothing comes after them. */
const told = new Map<string, string>();
/** Only the chat that is open is heard, and only while the user talks as well. */
function aloudHere(id: string, words: string) { if (words && settings.speak.on && id === state.active && handsFree()) say(words); }
function finished(id: string) {
  // The schedule tells how a task of its own went.
  if (isAlone(id)) return;
  const { items, title, plan } = state.sessions[id];
  const lastCheck = items.findLast((i) => i.type === "check");
  const unfinished = (lastCheck?.status === "incomplete" && items.at(-1) === lastCheck) || isOpen(plan);
  notify(id, `${unfinished ? "Not finished" : "Finished"}: ${title}`, items.findLast((i) => i.type === "agentMessage")?.text ?? "");
}

/** Sessions in which the user said yes to everything on the screen. */
const trusted = new Set<string>();
const answer = (yes: boolean) => ({ action: yes ? "accept" : "decline", content: yes ? {} : null, _meta: null });

/** Nobody is there to ask. What is harmless goes on, and the rest is not done and waits in the chat. False leaves it to the user. */
function askedAlone(method: string, p: any, id: number | string): boolean {
  const t = p.threadId, alone = isAlone(t), folder = state.sessions[t]?.cwd;
  const settle = (fine: boolean, what: string, yes: object, no: object) => { if (!fine) holdUp(t, what); engine.reply(id, fine ? yes : no); return true; };
  if (method === "mcpServer/elicitation/request" && alone) {
    const { tool_name: tool, tool_params: args = {} } = p._meta ?? {};
    // Without an answer from the rules it waits, too.
    const fine = p.serverName === "computer" && p._meta?.codex_approval_kind === "mcp_tool_call" ? invoke<boolean>("alone_holds", { tool, args, copies: kept().on }).then((held) => !held, () => false) : Promise.resolve(false);
    fine.then((ok) => settle(ok, onScreen(tool ?? "", args), answer(true), answer(false)));
    return true;
  }
  if (method === "item/commandExecution/requestApproval") {
    // A reason comes with a wish for more than the folder: other places, the internet, or another try without the fence. But the model
    // may leave it out, and then only what the command says tells where it writes.
    const command = plainCommand(p.command ?? ""), fine = !p.reason && (p.kind ?? "command") === "command" && !p.networkApprovalContext && !!command && harmless(command, kept().on) && stays(command, p.cwd, folder);
    return (fine || alone) && settle(fine, `${describe(command)}: ${command.replace(/\s+/g, " ").slice(0, 200)}`, { decision: "accept" }, { decision: "decline" });
  }
  if (method === "item/fileChange/requestApproval") {
    const changes: any[] = state.sessions[t]?.items.find((i) => i.id === p.itemId)?.changes ?? [], gone = changes.filter((c) => c.kind?.type === "delete");
    // Without copies for undo, a file that is there would be gone, and a new one may take the place of an old one.
    const fine = !p.reason && !p.grantRoot && changes.length > 0 && !gone.length && kept().on && changes.every((c) => [c.path, c.kind?.move_path ?? c.move_path].every((x) => !x || inside(x, folder ?? "")));
    return (fine || alone) && settle(fine, gone.length ? `Delete ${gone.map((c) => c.path).join(", ")}` : `Change files${changes.length ? `: ${changes.map((c) => c.path).join(", ")}` : ""}`, { decision: "accept" }, { decision: "decline" });
  }
  return false;
}

function onRequest(method: string, p: any, id: number | string) {
  // A helper of a run asks from a thread of its own. It is held to the rules of the run, and shows in its chat.
  const run = state.sessions[p.threadId] || checks.has(p.threadId) ? "" : runner();
  if (run && state.sessions[run]?.turn) p = { ...p, threadId: run };
  if (beganAlone(p.threadId) && askedAlone(method, p, id)) return;
  if (method === "mcpServer/elicitation/request" && p.serverName === "computer" && p._meta?.codex_approval_kind === "mcp_tool_call") {
    const { tool_name: tool, tool_params: args } = p._meta, title = state.sessions[p.threadId]?.title;
    if (title === undefined) return engine.reply(id, answer(false));
    // With the switch off the tool itself does nothing, and tells the model why.
    if (!settings.computer) return engine.reply(id, answer(true));
    if (state.mode !== "ask" || trusted.has(p.threadId)) return engine.reply(id, answer(true));
    set("approvals", (a) => [...a, { id, kind: "computer" as const, threadId: p.threadId, itemId: "", tool, args }]);
    return notify(p.threadId, `Needs you: ${title}`, `${onScreen(tool, args)}?`);
  }
  const add = (kind: Approval["kind"]) => {
    set("approvals", (a) => [...a, { id, kind, threadId: p.threadId, itemId: p.itemId, reason: p.reason, command: p.command }]);
    const title = state.sessions[p.threadId]?.title;
    if (title) notify(p.threadId, `Needs you: ${title}`, kind === "command" ? `Run this command? ${plainCommand(p.command ?? "")}` : "Apply this change?");
  };
  if (method === "item/commandExecution/requestApproval") return add("command");
  if (method === "item/fileChange/requestApproval") return add("file");
  engine.refuse(id, `Tephra does not support ${method}`);
}

function decideHere(a: Approval, decision: "accept" | "acceptForSession" | "decline") {
  set("approvals", (all) => all.filter((x) => x.id !== a.id));
  if (a.kind === "computer") {
    if (decision === "acceptForSession") trusted.add(a.threadId);
    // Clicking the button brought Tephra to the front; the window the model was using goes back there first.
    return void invoke("computer_step_back").catch(() => {}).then(() => engine.reply(a.id, answer(decision !== "decline")));
  }
  engine.reply(a.id, { decision });
}

const seesImages = (m: any) => !!m?.architecture?.input_modalities?.includes("image");
export const canSee = () => seesImages(currentModel());
/** Whether Codex was started with the screen tools. The user's switch is in the tools themselves. */
let tools = false;
export const hasTools = () => tools && canSee();

export const loadedModel = (list: any) => (list.data ?? []).find((m: any) => m.status?.value === "loaded");

/** Any error as a proper sentence. */
export function sentence(e: any) {
  let s = String(e?.message ?? e).trim();
  // Basalt's refusals arrive as JSON; only their message is for people.
  const inside = s.match(/\{.*"message"[\s\S]*\}/)?.[0];
  if (inside) try { const o = JSON.parse(inside); s = String(o.error?.message ?? o.message ?? s).trim(); } catch {}
  return s.charAt(0).toUpperCase() + s.slice(1) + (/[.!?…]$/.test(s) ? "" : ".");
}

export const idle = () => Object.values(state.sessions).every((s) => !s.turn && !s.checking);

let connecting = false, launched = false;
/** Codex runs without Basalt, only so that the chats can be read. */
let reading = false;
/** The models Basalt had last. Codex does not start without one. */
const lastModels = () => {
  try { const m = JSON.parse(localStorage.models ?? ""); if (m.list.data.some((x: any) => x.id === m.id)) return m as { list: { data: any[] }; id: string }; } catch {}
  return { list: { data: [{ id: "basalt" }] }, id: "basalt" };
};

/** Shows the chats while Basalt is not up. Nothing can be sent until it is. */
async function readChats() {
  const { list, id } = lastModels();
  await engine.start(list, id, onEvent);
  reading = true;
  for (const s of Object.values(state.sessions)) set("sessions", s.id, { ...cutOff(s), checking: false });
  set("chats", await invoke<string>("chats_root"));
  await loadSessions();
  await land();
}

/** Opens the chat that was open or, once at launch and only while the start screen is untouched, the last one. */
async function land() {
  const last = !launched && settings.reopen && !state.active && !state.folder && !state.fresh
    && Object.values(state.sessions).filter((s) => !s.hidden && !settings.archived.includes(s.id)).sort((a, b) => b.updated - a.updated)[0]?.id;
  launched = true;
  if (state.active || last) await openHere(state.active || (last as string));
}

/** Codex skips a check that nobody approved, so Tephra approves its own, and does not work without it. */
async function standGuard() {
  const find = async () => (await engine.request("hooks/list", { cwds: [] })).data.flatMap((d: any) => d.hooks).find((h: any) => h.command?.endsWith(" --guard"));
  const ours = await find().catch(() => null);
  if (!ours) throw "This Codex cannot ask Tephra before a command, so Tephra does not use it. Update Codex in Settings.";
  await engine.request("config/batchWrite", { edits: [{ keyPath: "hooks.state", value: { [ours.key]: { trusted_hash: ours.currentHash } }, mergeStrategy: "upsert" }], reloadUserConfig: true });
  if ((await find())?.trustStatus !== "trusted") throw "Tephra's check on commands did not start.";
}

export async function connect() {
  if (connecting) return;
  connecting = true;
  try {
    await invoke("basalt_address", { url: settings.address });
    const list = await invoke<any>("basalt_models");
    const model = loadedModel(list);
    if (!model) throw "Waiting for Basalt to finish loading a model.";
    set("restart", false);
    hands.clear();
    starting.clear();
    tools = seesImages(model) && (await invoke<boolean>("computer_ready").catch(() => false));
    await invoke("computer_switch", { on: settings.computer && tools });
    // A chat that was being read is read again below, so what the restart cuts off is no error.
    const cut = reading;
    reading = false;
    await engine.start(list, model.id, onEvent, null, compactLimit(model.context_length ?? 0), tools);
    localStorage.models = JSON.stringify({ list, id: model.id });
    await standGuard();
    for (const s of Object.values(state.sessions)) set("sessions", s.id, { ...cutOff(s), checking: false, ...(cut ? { error: "" } : {}) });
    set({ phase: "ready", message: "", models: list.data, model: model.id, approvals: [] });
    const efforts: string[] = model.reasoning?.supported_efforts ?? [];
    if (!efforts.includes(state.effort)) chooseHere("effort", model.reasoning?.default_effort ?? "");
    set("chats", await invoke<string>("chats_root"));
    await loadSessions();
    remember();
    await land();
    goOn().catch((e) => console.warn(e));
  } catch (e) {
    if (!reading) await readChats().catch((why) => console.warn("chats cannot be read yet", why));
    // What Windows says about a program that is not running helps nobody.
    const off = /os error 10061|actively refused/.test(String(e));
    set({ phase: "waiting", message: off ? `Basalt is not running.${reading ? " You can read your chats. Start Basalt to go on with them." : ""}` : sentence(e) });
    setTimeout(connect, 2000);
  } finally {
    connecting = false;
  }
}

/** What Codex is told about a model at its start. */
const facts = (m: any) => JSON.stringify([m?.id, m?.context_length, m?.architecture?.input_modalities, m?.reasoning]);

/** Follow Basalt: when it serves a different model, or the same one with another context length, restart Codex on it. */
export async function followModel() {
  if (state.phase !== "ready" || connecting) return;
  if (state.restart && idle()) return connect();
  const model = loadedModel(await invoke<any>("basalt_models").catch(() => ({})));
  if (model && (model.id !== state.model || (idle() && facts(model) !== facts(currentModel())))) connect();
}

export const restartSoon = far("restartSoon", () => set("restart", true));
/** What a chat goes on with once the restart that the model itself asked for is over. */
let goesOn: { id: string; words: string; at: number } | null = null;
export const goOnAfter = (id: string, words: string) => { goesOn = { id, words, at: Date.now() }; };
async function goOn() {
  const g = goesOn;
  goesOn = null;
  // The user may have gone on to other things long ago.
  if (!g || Date.now() - g.at > 900_000 || !state.sessions[g.id] || state.sessions[g.id].turn) return;
  if (state.active !== g.id) await openHere(g.id);
  await submitHere(g.words);
}
/** Set by voice.ts, which needs this file. */
export let handsFree = () => false;
export const hearsNow = (f: () => boolean) => { handsFree = f; };

const compacting = new Set<string>();
/** Sessions to compact as soon as their work is finished. */
const compactLater = new Set<string>();
async function compactNowHere(id = state.active) {
  const s = id ? state.sessions[id] : undefined;
  if (!s) return;
  if (s.turn || s.checking) return void compactLater.add(s.id);
  await loading.get(s.id);
  compacting.add(s.id);
  await engine.request("thread/compact/start", { threadId: s.id }).catch((e) => {
    compacting.delete(s.id);
    set("sessions", s.id, "error", sentence(e));
  });
}

export async function exportSession(id: string) {
  const title = state.sessions[id].title;
  const name = title.replace(/[<>:"/\\|?*\x00-\x1f]/g, " ").replace(/\s+/g, " ").trim().slice(0, 60).replace(/[. ]+$/, "") || "Session";
  if (WEB) {
    try {
      const file = URL.createObjectURL(new Blob([await invoke<string>("session_text", { id, title })], { type: "text/markdown" }));
      const a = Object.assign(document.createElement("a"), { href: file, download: `${name}.md` });
      a.click();
      setTimeout(() => URL.revokeObjectURL(file), 10_000);
    } catch (e) { set("sessions", id, "error", sentence(e)); }
    return;
  }
  try {
    const path = await pickPlace({ defaultPath: `${name}.md`, filters: [{ name: "Readable text", extensions: ["md"] }, { name: "Full Codex log", extensions: ["jsonl"] }] });
    if (path) await invoke("session_export", { id, title, path });
  } catch (e) {
    set("sessions", id, "error", sentence(e));
  }
}

async function loadSessions() {
  const { data } = await engine.request("thread/list", { limit: 200, sortKey: "updated_at", sourceKinds: ["appServer", "vscode", "cli"] });
  const jobs = await invoke<Record<string, { job: string; plan: Point[] }>>("job_lists").catch(() => ({} as Record<string, { job: string; plan: Point[] }>));
  batch(() => {
    for (const t of data)
      if (!state.sessions[t.id])
        set("sessions", t.id, { ...blank(t.id, settings.moved[t.id] ?? t.cwd), title: t.name || titleOf(t.preview ?? "") || "New chat", updated: t.updatedAt, ...jobs[t.id], wishes: readWishes(localStorage, t.id) });
  });
}

/** "never" also refuses every click. This asks for nothing but those, and onRequest then says yes. */
const ONLY_SCREEN = { granular: { sandbox_approval: false, rules: false, skill_approval: false, request_permissions: false, mcp_elicitations: true } };
/** With nobody there Codex asks about each command and change, and `askedAlone` answers. The mode counts for the user's own chats. */
const approvals = (alone = false) => ({ approvalPolicy: alone ? "untrusted" : state.mode === "ask" ? "on-request" : hasTools() ? ONLY_SCREEN : "never" });
const sandbox = (alone = false) => (state.mode === "full" && !alone ? "danger-full-access" : "workspace-write");
/** A task has no hand on Tephra itself, or it could start a chat that is not held back. The screen is there only if it needs it. */
const aloneTools = (screen: boolean) => ({ config: { "mcp_servers.tephra.enabled": false, ...(hasTools() && !screen ? { "mcp_servers.computer.enabled": false } : {}) } });
const turnPolicy = (alone: boolean) => ({
  ...approvals(alone),
  sandboxPolicy: state.mode === "full" && !alone
    ? { type: "dangerFullAccess" }
    : { type: "workspaceWrite", writableRoots: [], networkAccess: false, excludeTmpdirEnvVar: false, excludeSlashTmp: false },
});

// ---- The separate checker: a fresh session that decides whether the work is really finished.

const MAX_ROUNDS = 3;
const checks = new Map<string, { turn: string; text: string; done: (text: string) => void }>();
const diffs = new Map<string, string>();
const rounds = new Map<string, number>();

const READS = new Set(["read", "listFiles", "search"]);
/** Answers and plain look-ups need no check; edits and commands that may change something do. */
const changedSomething = (items: Item[]) =>
  items.some((i) => i.type === "fileChange" ||
    (i.type === "commandExecution" && !(i.commandActions?.length && i.commandActions.every((a: any) => READS.has(a.type)))));

const isPrompt = (i: Item) => i.type === "userMessage";
export const textOf = (i: Item) => i.content.map((c: any) => c.text ?? "").join("\n");
/** A message as the user wrote it, and the files that went with it. */
export const saidIn = (i: Item) => parted(unhinted(unreminded(i.content.map((c: any) => c.text ?? "").filter(Boolean).join("\n"))));
export const isFix = (i: Item) => isPrompt(i) && textOf(i).startsWith(fixPrompt([]).split("\n")[0]);

/** True once the work is settled, so a queued message may start. */
async function check(id: string): Promise<boolean> {
  const s = state.sessions[id];
  // The checker works without asking anybody, so it does not look over what a task did while nobody is there.
  if (!settings.checker || isAlone(id)) return true;
  const last = s.items.findLastIndex(isPrompt);
  const asked = s.items.findLastIndex((i) => isPrompt(i) && !isFix(i));
  if (!changedSomething(s.items.slice(last + 1))) return true;
  const work = s.items.slice(asked + 1);
  const note = `check-${Date.now()}`;
  const show = (fields: object) =>
    state.sessions[id] && set("sessions", id, "items", (i) => i.id === note, fields as any);
  set("sessions", id, { checking: true });
  set("sessions", id, "items", (i) => [...i, { id: note, type: "check", status: "inProgress", missing: [] }]);
  let verdict: Verdict | null = null;
  let thread = "";
  try {
    const r = await engine.request("thread/start", {
      cwd: s.cwd, model: state.model, sandbox: sandbox(), approvalPolicy: "never", ephemeral: true, ...(hasTools() ? { config: { "mcp_servers.computer.enabled": false } } : {}), developerInstructions: CHECKER,
    });
    thread = r.thread.id;
    const text = await new Promise<string>((done, fail) => {
      checks.set(thread, { turn: "", text: "", done });
      running.set(id, thread);
      engine.request("turn/start", {
        threadId: thread, model: state.model, effort: state.effort || null, outputSchema: VERDICT,
        input: [...s.items.filter(isPrompt).flatMap((i) => i.content.filter((c: any) => c.type === "image")), { type: "text", text_elements: [], text: checkPrompt({
          requests: s.items.filter((i) => isPrompt(i) && !isFix(i)).map(textOf),
          answer: work.findLast((i) => i.type === "agentMessage")?.text ?? "",
          commands: work.filter((i) => i.type === "commandExecution").map((i) => ({ command: i.command, exit: i.exitCode })),
          diff: diffs.get(id) ?? "",
        }) }],
      }).catch(fail);
    });
    verdict = readVerdict(text);
  } catch (e) {
    console.error("check failed", e);
  }
  checks.delete(thread);
  const stopped = running.get(id) !== thread;
  if (!stopped) running.delete(id);
  if (!stopped) set("sessions", id, { checking: false });
  if (!verdict || stopped) {
    show({ status: stopped ? "stopped" : "failed" });
    return !stopped;
  }
  const round = (rounds.get(id) ?? 0) + 1;
  rounds.set(id, round);
  show({ status: verdict.complete ? "completed" : "incomplete", missing: verdict.missing, checked: verdict.checked, last: round >= MAX_ROUNDS });
  saveChecks(id);
  if (verdict.complete || round >= MAX_ROUNDS || state.sessions[id].turn) return true;
  await send(id, fixPrompt(verdict.missing));
  return false;
}

// Codex does not know about checks, so Tephra keeps the verdicts: which prompt they followed, and what they said.
function saveChecks(id: string) {
  let prompt = 0;
  const kept = [];
  for (const i of state.sessions[id].items) {
    if (isPrompt(i)) prompt++;
    else if (i.type === "check" && i.status !== "inProgress") kept.push({ prompt, item: { ...i } });
  }
  localStorage[`checks/${id}`] = JSON.stringify(kept);
}

function withChecks(id: string, items: Item[]): Item[] {
  const kept: { prompt: number; item: Item }[] = JSON.parse(localStorage[`checks/${id}`] ?? "[]");
  const out: Item[] = [];
  let prompt = 0;
  const flushChecks = () => out.push(...kept.filter((k) => k.prompt === prompt).map((k) => k.item));
  for (const i of items) {
    if (isPrompt(i)) { if (prompt) flushChecks(); prompt++; }
    out.push(i);
  }
  if (prompt) flushChecks();
  // Where a folder got another name is known by the time, as that can happen while a chat is closed.
  for (const m of movesOf(id)) {
    const next = out.findIndex((i) => isPrompt(i) && i.at > m.at);
    out.splice(next < 0 ? out.length : next, 0, m);
  }
  return out;
}

/** The times the folder of a chat changed. Codex keeps no note of them that could be shown. */
const movesOf = (id: string): Item[] => JSON.parse(localStorage[`moves/${id}`] ?? "[]");
export function noteMove(id: string, from: string, to: string) {
  const old = movesOf(id), at = Date.now(), item = { id: `moved-${at}-${old.length}`, type: "moved", from, to, at };
  localStorage[`moves/${id}`] = JSON.stringify([...old, item]);
  if (state.sessions[id].loaded) set("sessions", id, "items", (i) => [...i, item]);
}

const running = new Map<string, string>(); // session -> its checker's thread
function stopCheck(id: string) {
  const thread = running.get(id);
  if (!thread) return;
  running.delete(id);
  set("sessions", id, { checking: false });
  const c = checks.get(thread);
  if (c?.turn) engine.request("turn/interrupt", { threadId: thread, turnId: c.turn }).catch(() => {});
  c?.done("");
}

/** The steps of a stored session. Each knows its turn, which is what Codex can go back to. */
const itemsOf = (thread: any): Item[] =>
  thread.turns.flatMap((t: any) => t.items.map((i: any) => normal({ ...i, turnId: t.id, at: (t.startedAt ?? 0) * 1000, stopped: t.status === "interrupted" })));

/** A copy of a session: all of it, up to and with one turn, or only what came before one. */
async function copyOf(id: string, part: { lastTurnId?: string; beforeTurnId?: string }, title: string) {
  const old = state.sessions[id];
  const r = await engine.request("thread/fork", { threadId: id, model: state.model || lastModels().id, modelProvider: "basalt", cwd: old.cwd, sandbox: sandbox(), ...approvals(), ...part });
  const items = itemsOf(r.thread), prompts = items.filter(isPrompt).length;
  const kept = JSON.parse(localStorage[`checks/${id}`] ?? "[]").filter((k: any) => k.prompt <= prompts);
  if (kept.length) localStorage[`checks/${r.thread.id}`] = JSON.stringify(kept);
  // A copy of only the first part has only what happened until then.
  const whole = !part.lastTurnId && !part.beforeTurnId, until = Math.max(0, ...items.map((i) => i.at ?? 0));
  const moves = movesOf(id).filter((m) => whole || m.at <= until);
  if (moves.length) localStorage[`moves/${r.thread.id}`] = JSON.stringify(moves);
  // A whole copy goes on with the same list. One that ends earlier does not, as the list may tell of what came later.
  const list = whole && isOpen(old.plan) ? { plan: old.plan.map((q) => ({ ...q })), job: old.job } : {};
  set("sessions", r.thread.id, { ...blank(r.thread.id, r.cwd ?? old.cwd), title, items: withChecks(r.thread.id, items), loaded: true, ...list });
  // A wish goes along if the message it was said in does.
  const told = items.filter(isPrompt).flatMap((i) => wishesIn(saidIn(i).words, true)), wishes = old.wishes?.filter((w) => told.includes(w)) ?? [];
  if (wishes.length) setWishes(r.thread.id, wishes);
  if (list.plan) invoke("job_keep", { id: r.thread.id, job: list.job ?? "", plan: list.plan }).catch(() => {});
  engine.request("thread/name/set", { threadId: r.thread.id, name: title }).catch(() => {});
  set("active", r.thread.id);
  return r.thread.id as string;
}

async function forkHere(id: string, lastTurnId?: string) {
  const base = state.sessions[id].title.replace(/ \(forkHere(?: \d+)?\)$/, ""), names = new Set(Object.values(state.sessions).map((s) => s.title));
  let title = `${base} (fork)`;
  for (let n = 2; names.has(title); n++) title = `${base} (fork ${n})`;
  await copyOf(id, lastTurnId ? { lastTurnId } : {}, title).catch((e) => set("sessions", id, "error", sentence(e)));
}

/** True from the press of Send until the model has the message. Going back to an earlier message has to wait for that. */
export const sending = () => !!current()?.items.some((i) => i.local);

/** The session as it was before the last step back, to return to until the new one gets a message. */
const [rewound, setRewound] = createSignal<{ now: string; before: string } | null>(null);
/** In a browser the window says whether there is one. */
const [undo, setUndo] = createSignal(false);
export { setUndo };
export const canUndoEdit = () => (WEB ? undo() : !!rewound() && rewound()!.now === state.active && !current()?.turn && !sending());

/** Goes back to before a message and puts it in the message box. Files stay as they are. */
async function editHere(id: string, item: Item) {
  const s = state.sessions[id];
  try {
    const now = await copyOf(id, { beforeTurnId: item.turnId }, s.title);
    const last = rewound();
    if (last?.now === id) removeHere(id, true); // a step back from a step back: the first one stays the one to return to
    setRewound({ now, before: last?.now === id ? last.before : id });
    set("sessions", id, "hidden", true);
    const { words, files } = saidIn(item);
    set("draft", { text: words, files, images: item.content.filter((c: any) => c.type === "image" && c.url?.startsWith("data:")).map((c: any) => c.url) });
  } catch (e) {
    set("sessions", id, "error", sentence(e));
  }
}
export const clearDraft = () => set("draft", null);
function undoEditHere() {
  const r = rewound();
  if (!r) return;
  setRewound(null);
  set("sessions", r.before, "hidden", false);
  set("draft", { text: "", images: [], files: [] });
  openHere(r.before);
  removeHere(r.now, true);
}

/** Deletes the message being edited and all that came after it. */
async function dropEditHere() {
  if (!canUndoEdit()) return;
  set("draft", { text: "", images: [], files: [] });
  await leaveOut();
}
/** Deletes a message and all that came after it. Files stay as they are. */
async function removeFromHere(id: string, item: Item) {
  if (state.sessions[id].turn) return;
  await editHere(id, item);
  // If the step back failed, the session says why and stays as it is.
  if (state.active !== id) await dropEditHere();
}

/** Sessions being read. A message sent meanwhile waits for that, or it would be sent to a session Codex does not have yet. */
const loading = new Map<string, Promise<void>>();
async function openHere(id: string) {
  set("active", id);
  const s = state.sessions[id];
  if (s.loaded) return void lookAt(id);
  let done!: () => void;
  loading.set(id, new Promise((r) => (done = r)));
  try {
    const r = reading ? await engine.request("thread/read", { threadId: id, includeTurns: true })
      : await engine.request("thread/resume", { threadId: id, model: state.model, modelProvider: "basalt", ...approvals(isAlone(id)), ...(isAlone(id) ? aloneTools(!handless(id)) : {}), ...where(id) });
    if (!isAlone(id)) noMore(id);
    set("sessions", id, { items: [...withChecks(id, itemsOf(r.thread)), ...state.sessions[id].items.filter((i) => i.local)], loaded: true });
    // Codex counts again only with the next answer; until then the log knows how full the session was.
    const size = await invoke<number>("session_size", { id }).catch(() => 0);
    if (size && !state.sessions[id]?.tokens) set("sessions", id, "tokens", size);
  } catch (e) {
    set("sessions", id, "error", sentence(e));
  } finally {
    loading.delete(id);
    done();
    lookAt(id);
  }
}

const firstLine = (text: string) => text.trim().split("\n")[0].slice(0, 80);
/** The first line of a message, or the name of its file if it has no words. */
const titleOf = (text: string) => { const { words, files } = parted(unhinted(unreminded(text))); return firstLine(words) || (files[0]?.name ?? ""); };

async function renameHere(id: string, title: string) {
  const old = state.sessions[id].title;
  if (!title || title === old) return;
  set("sessions", id, "title", title);
  await engine.request("thread/name/set", { threadId: id, name: title }).catch((e) => {
    set("sessions", id, { title: old, error: sentence(e) });
  });
}

const mark = (list: "pinned" | "archived" | "order", id: string, on: boolean) => {
  if (on !== settings[list].includes(id)) change(list, on ? [...settings[list], id] : settings[list].filter((x: string) => x !== id));
};
function pinHere(id: string, on: boolean) {
  mark("pinned", id, on);
  if (on) mark("archived", id, false);
}
/** Folds a session away at the end of the list, where it can still be opened and brought back. */
function archiveHere(id: string, on: boolean) {
  if (on && state.active === id) newSessionHere();
  mark("archived", id, on);
}

/** Deletes a session. One that shares its folder with a copy leaves the folder alone. */
async function removeHere(id: string, shared = Object.values(state.sessions).some((s) => s.id !== id && s.cwd === state.sessions[id].cwd)) {
  const s = state.sessions[id];
  stopCheck(id);
  if (s.turn) await engine.request("turn/interrupt", { threadId: id, turnId: s.turn }).catch(() => {});
  try {
    await engine.request("thread/delete", { threadId: id });
  } catch (e) {
    return set("sessions", id, "error", sentence(e));
  }
  if (!shared) invoke("chat_close", { path: s.cwd });
  invoke("job_keep", { id, job: "", plan: [] }).catch((e) => console.warn(e));
  localStorage.removeItem(`checks/${id}`);
  localStorage.removeItem(`moves/${id}`);
  keepWishes(localStorage, id, []);
  forgetWork(localStorage, id);
  mark("pinned", id, false);
  mark("archived", id, false);
  mark("order", id, false);
  if (settings.moved[id]) change("moved", id, undefined!);
  diffs.delete(id);
  batch(() => {
    if (state.active === id) set("active", null);
    set("approvals", (a) => a.filter((x) => x.threadId !== id));
    set("sessions", id, undefined!);
  });
}

const CLUTTER = /(^|[\\/])(__pycache__|node_modules|\.git|\.venv)([\\/]|$)/;
/** Project files matching what follows an @ in the message box. */
async function findFilesHere(query: string): Promise<string[]> {
  const root = current()?.cwd ?? state.folder;
  if (!root || !query) return [];
  const r = await engine.request("fuzzyFileSearch", { query, roots: [root], cancellationToken: "at-files" });
  return r.files.map((f: any) => f.path).filter((path: string) => !CLUTTER.test(path)).slice(0, 8);
}

let queued = 0;
function enqueueHere(text: string, images: string[], files: Attached[] = []) {
  const s = current();
  if (s) set("sessions", s.id, "queue", (q) => [...q, { id: ++queued, text, images, files }]);
}
function unqueueHere(id: string, item: number) {
  set("sessions", id, "queue", (q) => q.filter((x) => x.id !== item));
}

/** Start the next queued message, if nothing is running. A stop leaves the queue waiting. */
const draining = new Set<string>();
export async function drain(id: string) {
  const s = state.sessions[id];
  if (s && !s.turn && !s.checking && compactLater.delete(id)) return void compactNowHere(id);
  if (!s || s.turn || s.checking || !s.queue.length || state.phase !== "ready") return;
  if (draining.has(id)) return;
  draining.add(id);
  const first = s.queue[0].id;
  let files: Attached[] = [];
  try {
    if (!(await lookAt(id)) || s.queue[0]?.id !== first) return;
    // It stays in the queue until its files are where the model finds them.
    files = await place(s.cwd, s.queue[0].files);
    if (files.length && state.sessions[id]) set("sessions", id, "queue", (q) => q.id === first, "files", files);
  } catch (e) {
    return void (state.sessions[id] && set("sessions", id, "error", sentence(e)));
  } finally { draining.delete(id); }
  if (!state.sessions[id] || s.turn || s.checking || s.queue[0]?.id !== first) return;
  const next = { ...s.queue[0] };
  unqueueHere(id, next.id);
  rounds.delete(id);
  join(id);
  send(id, next.text, [...next.images], false, files);
}

const NO_FOLDER = "The user chose no project. The current folder is an empty one made for this session.";
/** Now, as a folder name: 2026-12-22-143205. */
const stamp = () => {
  const d = new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString();
  return `${d.slice(0, 10)}-${d.slice(11, 19).replace(/:/g, "")}`;
};

/** Whether the screen tools of a session started. Without them a model writes its own clumsy ones, so nothing is sent then. */
const hands = new Map<string, boolean>();
const starting = new Set<string>();
const waitingForHands: (() => void)[] = [];
/** In a copy of a chat, such as the one an edit makes, Codex starts the tools only when they are used. It never says that
 * they are ready there, but it lists them. */
const listsHands = (id: string): Promise<boolean> => engine.request("mcpServerStatus/list", { threadId: id })
  .then((r) => r.data.some((s: any) => s.name === "computer" && Object.keys(s.tools ?? {}).length > 0), () => false);
async function haveHands(id: string, again = false): Promise<void> {
  if (!settings.computer || !hasTools() || handless(id)) return;
  for (const end = Date.now() + 20_000; !hands.has(id) && state.sessions[id] && Date.now() < end;) {
    if (!starting.has(id) && (await listsHands(id)) && !starting.has(id)) hands.set(id, true);
    else if (!hands.has(id)) await new Promise<void>((r) => { waitingForHands.push(r); setTimeout(r, 500); });
  }
  if (!state.sessions[id] || hands.get(id)) return;
  hands.delete(id);
  // A restart brings them back. The message waits for it and then goes out by itself.
  if (!again && idle() && state.active === id) {
    await connect();
    if (state.phase === "ready" && state.sessions[id]?.loaded) return haveHands(id, true);
  } else restartSoon();
  throw "The screen tools did not start, so nothing was sent.";
}

const inputOf = (text: string, images: string[]) => [...images.map((url) => ({ type: "image", url })), ...(text ? [{ type: "text", text, text_elements: [] }] : [])];
/** Goes up with every message sent, so that the window goes to it. */
export const [sentCount, setSentCount] = createSignal(0);
function showSent(id: string, text: string, images: string[], files: Attached[] = []) {
  set("sessions", id, "items", (i) => [...i, { id: `local-${Date.now()}`, type: "userMessage", local: true, content: inputOf(withFiles(text, files), images) }]);
  if (id === state.active) setSentCount((n) => n + 1);
}
const unshow = (id: string) => state.sessions[id] && set("sessions", id, "items", (i) => i.filter((x) => !x.local));

async function submitHere(text: string, images: string[] = [], files: Attached[] = []) {
  heardDone(text);
  goesOn = null;
  let s = current(), made = false;
  if (!s) {
    const folder = state.folder;
    if (folder && !(await isThere(folder))) throw "That folder is not there any more, so nothing was sent.";
    const cwd = folder || (await invoke<string>("chat_open", { name: stamp() }));
    const r = await engine.request("thread/start", {
      cwd, model: state.model, sandbox: sandbox(), ...approvals(), ...(folder ? {} : { developerInstructions: NO_FOLDER }),
    });
    const id = r.thread.id;
    set("sessions", id, { ...blank(id, r.cwd), title: firstLine(text) || files[0]?.name || "Image", loaded: true });
    set("active", id);
    s = state.sessions[id];
    made = true;
  }
  // Without its folder the model would find nothing there and might start all over.
  if (!made && !s.turn && !(await lookAt(s.id))) throw "The folder of this chat is missing, so nothing was sent.";
  // What was sent shows at once, whatever still has to start before the model gets it.
  const id = s.id;
  join(id);
  archiveHere(id, false);
  showSent(id, text, images, files);
  try {
    if (!s.turn) { await loading.get(id); await haveHands(id); }
    files = await place(s.cwd, files);
  } catch (e) {
    if (!state.sessions[id]) return;
    // The words go back into the box only where they were typed. In a chat that is no longer open they stay as not sent.
    if (state.active !== id) return void set("sessions", id, { error: sentence(e), items: state.sessions[id].items.map((i) => (i.local ? { ...i, local: false, failed: true } : i)) });
    unshow(id);
    if (made) removeHere(id);
    throw e;
  }
  if (!state.sessions[id]) return;
  stopCheck(s.id);
  rounds.delete(s.id);
  await send(s.id, text, images, true, files);
  if (rewound()?.now === s.id && !state.sessions[s.id].error) await leaveOut();
}

/** Makes a step back final: the session as it was before leaves the list. Codex keeps it among its archived ones. */
async function leaveOut() {
  const back = rewound();
  if (!back) return;
  setRewound(null);
  invoke("job_keep", { id: back.before, job: "", plan: [] }).catch(() => {});
  if (settings.order.includes(back.before)) change("order", settings.order.map((x: string) => (x === back.before ? back.now : x)));
  if (settings.pinned.includes(back.before)) { mark("pinned", back.before, false); mark("pinned", back.now, true); }
  await engine.request("thread/archive", { threadId: back.before }).then(() => set("sessions", back.before, undefined!), () => set("sessions", back.before, "hidden", false));
}

async function send(id: string, text: string, images: string[] = [], shown = false, files: Attached[] = []) {
  const s = state.sessions[id];
  const input = inputOf(withFiles(text, files) + hint(text) + (isAlone(id) ? "" : reminder(text, readTrail(localStorage), id, Date.now())), images);
  if (!shown) showSent(id, text, images, files);
  // Deleting many files needs a yes of the user, and this is where it is looked for. What a scheduled task says is none.
  if (tools && !isAlone(id)) await invoke("computer_said", { words: text }).catch(() => {});
  try {
    // A message sent while the agent works steers the work in progress.
    if (s.turn) {
      set("sessions", id, "items", (i) => !!i.local, "steers", true);
      try {
        // Marked first, so that nothing is done in between that the message may speak against.
        if (tools) await invoke("computer_spoke", { session: id, words: text, moment: "before" }).catch(() => {});
        await engine.request("turn/steer", { threadId: id, expectedTurnId: s.turn, input });
        if (tools) invoke("computer_spoke", { session: id, words: text, moment: "after" }).catch(() => {});
      } catch {
        if (tools) invoke("computer_spoke", { session: id, words: text, moment: "never" }).catch(() => {});
        // The work ended, or cannot be steered, at that moment: send it next instead of losing it.
        unshow(id);
        set("sessions", id, "queue", (q) => [{ id: ++queued, text, images, files }, ...q]);
        drain(id);
      }
    } else {
      // The model starts with these words, so its hands need not wait for them.
      if (tools) {
        invoke("computer_hears", { on: false }).catch(() => {});
        invoke("computer_spoke", { session: id, words: "", moment: "never" }).catch(() => {});
      }
      atEase(id);
      const r = await engine.request("turn/start", { threadId: id, input, model: state.model, effort: state.effort || null, ...turnPolicy(isAlone(id)), ...where(id) });
      if (r.turn.status === "inProgress") set("sessions", id, "turn", r.turn.id);
    }
  } catch (e) {
    if (!state.sessions[id]) return;
    set("sessions", id, "items", (i) => !!i.local, { local: false, failed: true });
    set("sessions", id, "error", sentence(e));
  }
}

/** Starts a chat for a task while nobody is there. The user's own chat stays open. It fails only as long as nothing was sent. */
export async function beginAlone(title: string, words: string, more: { folder: string; screen: boolean; note: string }): Promise<string> {
  if (more.folder && !(await isThere(more.folder))) throw "Its folder is not there any more.";
  const cwd = more.folder || (await invoke<string>("chat_open", { name: stamp() }));
  const r = await engine.request("thread/start", { cwd, model: state.model, sandbox: sandbox(true), ...approvals(true), ...aloneTools(more.screen), developerInstructions: `${more.note}${more.folder ? "" : ` ${NO_FOLDER}`}` });
  const id = r.thread.id as string;
  beAlone(id, more.screen);
  // From here on only this chat and its helpers are held back, and no longer the user's own. The tools know a chat by this number.
  await invoke("alone", { on: true, chat: r.thread.sessionId || id });
  set("sessions", id, { ...blank(id, r.cwd), title, loaded: true });
  showSent(id, words, []);
  try { if (more.screen) await haveHands(id); } catch (e) { await removeHere(id, !!more.folder); noMore(id); throw e; }
  await send(id, words, [], true);
  engine.request("thread/name/set", { threadId: id, name: title }).catch(() => {});
  return id;
}
/** Ends the work in a chat that need not be the open one. */
export function halt(id: string) {
  const s = state.sessions[id];
  if (s) stopCheck(id);
  if (s?.turn) engine.request("turn/interrupt", { threadId: id, turnId: s.turn }).catch(() => {});
}

function stopHere() {
  const s = current();
  if (s) stopCheck(s.id);
  if (s?.turn) engine.request("turn/interrupt", { threadId: s.id, turnId: s.turn }).catch((e) => set("sessions", s.id, "error", sentence(e)));
}

/** Whether nobody can see the numbers: the window is hidden and no other device is let in. */
const unseen = () => document.hidden && !settings.remote;

/** Basalt's record of recent requests, newest first. */
export type Request = {
  id: string; time: number; duration_s: number; finish: string; prompt_tokens: number; reused: number; output_tokens: number;
  prompt_ms: number; decode_tok_s: number; ttft_s: number | null; drafts_offered: number | null; drafts_accepted: number | null;
};

// Basalt lists only its latest requests; the ones seen are kept so the timeline can show their prefill too.
const past = new Map<string, Request>();
export const pastRequest = (input: number, output: number) =>
  WEB ? state.basalt.requests.find((r) => r.prompt_tokens === input && r.output_tokens === output) : past.get(`${input}/${output}`);

/** Basalt's own count of the prompt it is reading now. Tokens it already had count as read. */
let from: { id: number; at: number; done: number } | null = null;
/** A prompt that is mostly cached is read in a blink. Showing that would only make the numbers flicker. */
const BLINK = 600;
let seen = { id: 0, at: 0 };
export async function pollReading() {
  if (state.phase !== "ready" || unseen()) return;
  try {
    const rows = await invoke<any[]>("basalt_slots");
    const row = rows.find((r) => r.state === "prefill");
    if (!row) { from = null; if (state.reading) set({ prefilled: state.reading.speed || state.prefilled, reading: null }); return; }
    const done: number | null = row.prefill_done, now = Date.now();
    if (seen.id !== row.started) seen = { id: row.started, at: now };
    // Speed counts from the first figure seen, since what came before it was mostly reused.
    if (from?.id !== row.started) from = null;
    if (done !== null && !from) from = { id: row.started, at: now, done };
    const speed = from && done! > from.done ? ((done! - from.done) / (now - from.at)) * 1000 : 0;
    if (now - seen.at >= BLINK) set("reading", { done, total: row.prompt_tokens, speed: speed || (state.reading?.speed ?? 0) });
  } catch {
    set("reading", null);
  }
}

const MIN_PREFILL_TOKENS = 128;
let lastPrefillId = "";
export async function pollSpeed() {
  if (WEB || state.phase !== "ready" || unseen()) return;
  try {
    const m = await invoke<any>("basalt_metrics");
    const requests: Request[] = [...(m.requests ?? [])].sort((a, b) => b.time - a.time);
    for (const r of requests) past.set(`${r.prompt_tokens}/${r.output_tokens}`, r);
    const last = requests[0];
    // The last meaningful prefill speed stays on screen; tiny cached turns are skipped so KV overhead doesn't distort it.
    const big = requests.find((r) => r.prompt_ms > 0 && r.prompt_tokens - r.reused >= MIN_PREFILL_TOKENS);
    if (!state.reading) {
      if (big && (!state.prefilled || big.id !== lastPrefillId)) {
        lastPrefillId = big.id;
        set("prefilled", ((big.prompt_tokens - big.reused) / big.prompt_ms) * 1000);
      } else if (!state.prefilled && last?.prompt_ms && last.prompt_tokens > last.reused) {
        set("prefilled", ((last.prompt_tokens - last.reused) / last.prompt_ms) * 1000);
      }
    }
    if (state.prefilled) localStorage.prefilled = String(state.prefilled);
    // Between requests Basalt reports no speed, so the last one stays on screen, even after a restart.
    const tokS = m.live.tok_s || last?.decode_tok_s || state.speed.tokS;
    const cache = last?.prompt_tokens ? last.reused / last.prompt_tokens : state.speed.cache;
    if (tokS !== state.speed.tokS || cache !== state.speed.cache) localStorage.speed = JSON.stringify({ tokS, cache });
    set("speed", { tokS, cache, state: m.live.state ?? "" });
    set("basalt", { requests, gpu: m.hardware?.gpus?.[0] ?? null, totals: m.totals });
  } catch {
    set("speed", "state", "offline");
  }
}

// ---- What a browser asks the window to do. In the window these are the functions themselves.

export const newSession = far("newSession", newSessionHere), choose = far("choose", chooseHere), compactNow = far("compactNow", () => compactNowHere());
export const fork = far("fork", forkHere), rename = far("rename", renameHere), pin = far("pin", pinHere), archive = far("archive", archiveHere);
export const findFiles = far("findFiles", findFilesHere), enqueue = far("enqueue", enqueueHere), unqueue = far("unqueue", unqueueHere);
export const submit = far("submit", submitHere), stop = far("stop", stopHere);
export const remove = far("remove", (id: string) => removeHere(id));
/** One after another, so that the last chat of a folder knows it is the last. One that fails stays, with the reason in it. */
export const removeAll = far("removeAll", async (ids: string[]) => { for (const id of ids) if (state.sessions[id]) await removeHere(id); });
export const decide = far("decide", (a: Pick<Approval, "id">, decision: "accept" | "acceptForSession" | "decline") => {
  const mine = state.approvals.find((x) => x.id === a.id);
  if (mine) decideHere(mine, decision);
});
/** Opens the chat here at once; its steps follow when the window has them. */
const openFar = far("open", openHere);
export const open = (id: string) => { if (WEB) set("active", id); return openFar(id); };

/** True while a message goes back into the box of another device, so the one in this window stays as it is. */
export const away = { on: false };
const elsewhere = async (go: () => unknown) => {
  away.on = true;
  try { await go(); const draft = state.draft && { ...state.draft }; set("draft", null); return draft; } finally { away.on = false; }
};
const editFar = far("edit", (id: string, item: Pick<Item, "id">) => elsewhere(() => { const mine = state.sessions[id].items.find((i) => i.id === item.id); return mine && editHere(id, mine); }));
export const edit = async (id: string, item: Item) => (WEB ? set("draft", await editFar(id, { id: item.id } as any)) : editHere(id, item));
const dropFar = far("dropEdit", () => elsewhere(dropEditHere));
export const dropEdit = async () => (WEB ? set("draft", await dropFar()) : dropEditHere());
const removeFromFar = far("removeFrom", (id: string, item: Pick<Item, "id">) => elsewhere(() => { const mine = state.sessions[id].items.find((i) => i.id === item.id); return mine && removeFromHere(id, mine); }));
export const removeFrom = async (id: string, item: Item) => (WEB ? void (await removeFromFar(id, { id: item.id } as any)) : removeFromHere(id, item));
const undoFar = far("undoEdit", () => elsewhere(undoEditHere));
export const undoEdit = async () => (WEB ? set("draft", await undoFar()) : undoEditHere());

/** Uses another Basalt. */
export const useAddress = far("useAddress", async (url: string) => {
  await invoke("basalt_address", { url });
  change("address", url.trim());
  if (idle()) connect(); else restartSoon();
});

here.chat = () => state.active;
here.folder = () => state.folder;
