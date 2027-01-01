// What the model may do with Tephra itself when the user asks for it by voice or in the chat. The words come from own.rs.
// Everything it changes shows for a while with an Undo button. Full access, administrator rights, sharing the mouse, linking
// phones and removing chats are not here, so that a misheard sentence or words on a page can never switch them.
import { Channel, far, invoke, WEB } from "./bridge";
import { createEffect, createRoot, createSignal } from "solid-js";
import { change, clampTokens, compactLimit, CORNERS, most, settings, VIEWS } from "./settings";
import { archive, choose, current, currentModel, goOnAfter, newSession, open, pin, rename, restartSoon, type Session, sentence, state, submit } from "./store";
import { deeds, onSchedule } from "./schedule";
import { isAlone } from "./alone";
import { OWN, ownVoice, setVolume, SPEAKS, talkers } from "./speak";
import { lessonDeeds, listenToWatch, onLesson } from "./lessons";
import { kept, refreshKept, undoTurns } from "./kept";
import { type Doubt, inShort, jobRequests, type Report, requests, told, turnsOf } from "./undo";
import { chooseVoice, refreshVoice, VOICE_NAMES } from "./voice";

type Done = { words: string; undo?: () => unknown; /** What its button says, if not Undo. */ label?: string };
const [notice, setNotice] = createSignal<Done | null>(null);
export { notice };
let hides = 0;
export const hideNotice = () => { clearTimeout(hides); setNotice(null); };
function tell(words: string, undo?: () => unknown, label?: string, time = 15_000) {
  hideNotice();
  setNotice({ words, undo, label });
  hides = window.setTimeout(hideNotice, time);
}
export const undo = () => { const n = notice(); hideNotice(); Promise.resolve(n?.undo?.()).catch((e) => console.warn(e)); };

const undoFar = far("undoWork", undoTurns);
/** The files that are asked about, for the list under the request, with what a yes puts back. */
const [question, setQuestion] = createSignal<{ turns: string[]; files: [string, Doubt][] } | null>(null);
export { question };
export const leaveThem = () => { setQuestion(null); hideNotice(); };
/** The long job of a chat and the last turn that belongs to it. A new request empties a list that is done, so it is written down here. */
const ends = "jobs-last";
export function jobOf(s: Session): { job: string; last?: string } | undefined {
  if (s.job && s.plan.length) return { job: s.job };
  try { return JSON.parse(localStorage.getItem(ends) ?? "{}")[s.id]; } catch {}
}
function noteJobs() {
  createEffect(() => {
    for (const s of Object.values(state.sessions)) {
      if (!s.turn || !s.job || !s.plan.length) continue;
      const all = JSON.parse(localStorage.getItem(ends) ?? "{}");
      if (all[s.id]?.job === s.job && all[s.id].last === s.turn) continue;
      delete all[s.id];
      localStorage.setItem(ends, JSON.stringify(Object.fromEntries([...Object.entries(all), [s.id, { job: s.job, last: s.turn }]].slice(-100))));
    }
  });
}
/** Undoes the work of these turns and shows what came of it. A question stays longer, and its button is the user's yes. */
export async function undoWork(turns: string[], anyway = false): Promise<Report | undefined> {
  try {
    const r = await undoFar(turns, anyway), { line, ask } = told(r);
    if (WEB) await refreshKept();
    setQuestion(ask ? { turns, files: r.asks } : null);
    if (ask) tell(line, () => undoWork(turns, true), "Put back anyway", 60_000);
    else if (r.held.length || r.failed.length) tell(line, () => undoWork(turns), "Try again", 60_000);
    else if (r.id) tell(line, () => undoWork([r.id!]), "Do again");
    else tell(line);
    return r;
  } catch (e) { tell(sentence(e)); }
}
/** What the model was told to ask, by chat, and how much the user had said by then. Its own yes does not count. */
const asked = new Map<string, { turns: string; said: number }>();
const said = (s: Session) => s.items.filter((i) => i.type === "userMessage" && !i.content?.[0]?.text?.startsWith("Tephra's checker found")).length;

/** The chat whose model asks. */
const asker = (): Session | undefined => {
  const works = Object.values(state.sessions).filter((s) => s.turn);
  return works.find((s) => s.items.some((i) => i.type === "mcpToolCall" && i.server === "tephra" && i.status === "inProgress")) ?? works.find((s) => s.id === state.active) ?? works[0] ?? current();
};
const listed = (archived = false) => Object.values(state.sessions).filter((s) => !s.hidden && settings.archived.includes(s.id) === archived).sort((a, b) => b.updated - a.updated);
const same = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
/** The one chat with that name. Words are compared without marks, as a voice gives none. */
export function pickByName<T extends { title: string }>(all: T[], name: string): T {
  const want = same(name), exact = all.filter((s) => same(s.title) === want), part = exact.length ? exact : all.filter((s) => want && same(s.title).includes(want));
  if (part.length === 1) return part[0];
  if (!part.length) throw `There is no chat named ${name}. The newest ones: ${all.slice(0, 12).map((s) => s.title).join("; ")}.`;
  throw `Several chats fit: ${part.slice(0, 12).map((s) => s.title).join("; ")}. Ask the user which one.`;
}

type Choice = { now: () => string; can: () => { value: string; label: string }[]; set: (v: string) => unknown;
  /** A number of tokens that is not in the list, if any will do. */
  number?: (n: number) => number; /** When it counts, if not at once. */ later?: string };
const YES = [{ value: "on", label: "On" }, { value: "off", label: "Off" }];
const plain = (all: string[]) => all.map((value) => ({ value, label: value }));
const readout = (name: "on" | "feed" | "corner" | "place", v: unknown) => change("readout", name as any, v as any);
const SETTINGS: Record<string, Choice> = {
  "chat detail": { now: () => settings.view, can: () => VIEWS, set: (v) => change("view", v) },
  "thinking": { now: () => state.effort, can: () => plain(currentModel()?.reasoning?.supported_efforts ?? []), set: (v) => choose("effort", v) },
  "on-screen numbers": { now: () => (settings.readout.on ? "on" : "off"), can: () => YES, set: (v) => readout("on", v === "on") },
  "on-screen chat": { now: () => (settings.readout.on && settings.readout.feed ? "on" : "off"), can: () => YES, set: (v) => { if (v === "on") readout("on", true); readout("feed", v === "on"); } },
  "on-screen position": { now: () => settings.readout.corner, can: () => CORNERS, set: (v) => readout("corner", v) },
  "on-screen chat side": { now: () => settings.readout.place || "automatic", can: () => plain(["automatic", "above", "below", "left", "right"]), set: (v) => readout("place", v === "automatic" ? "" : v) },
};
/** The settings and, of the speech models, those that are here. Another one would be a download, which is up to the user. */
async function offered(): Promise<Record<string, Choice>> {
  const info = await refreshVoice(), model = currentModel(), context = model?.context_length ?? 0;
  const tokens = (all: number[]) => all.map((n) => ({ value: String(n), label: `${n.toLocaleString("en-US")} tokens` }));
  const always: Record<string, Choice> = { ...SETTINGS };
  if (SPEAKS) always["talk back"] = { now: () => (settings.speak.on ? "on" : "off"), can: () => YES, set: (v) => change("speak", "on", v === "on") };
  if (await invoke<boolean>("wake_here").catch(() => false)) always["start by voice"] = { now: () => (settings.wake.on ? "on" : "off"), can: () => YES, set: (v) => change("wake", "on", v === "on") };
  if (SPEAKS && settings.speak.on) always["talk back volume"] = { now: () => `${settings.speak.volume}%`, can: () => [25, 50, 100, 150, 200].map((n) => ({ value: String(n), label: `${n}%` })), number: (n) => Math.round(Math.min(200, Math.max(10, n))), set: (v) => { change("speak", "volume", Number(v)); setVolume(Number(v)); } };
  if (SPEAKS && talkers().ready) always["talk back voice"] = { now: () => ownVoice() ?? "a voice of Windows", can: () => plain(talkers().voices.map((v) => v.name)), set: (v) => change("speak", "voice", OWN + v) };
  if (context) {
    always["compaction"] = { now: () => String(compactLimit(context) ?? most(context)), can: () => tokens([0.5, 0.6, 0.7, 0.8, 0.9].map((p) => clampTokens(context * p, context))), number: (n) => clampTokens(n, context),
      set: (v) => { change({ compactBy: "tokens", compactAt: Number(v) }); restartSoon(); }, later: "It counts as soon as your work here is done, as Tephra then starts its engine again. End your work now" };
    const own = (await invoke<{ id: string; tokens: number | null }[]>("basalt_contexts", { id: model.id }).catch(() => []) ?? []).find((m) => m.id === model.id);
    if (own) always["context length"] = { now: () => String(own.tokens ?? context), can: () => tokens([32_768, 65_536, 131_072, 262_144]), number: (n) => Math.round(Math.min(1 << 20, Math.max(8192, n))),
      set: (v) => invoke("set_basalt_context", { id: model.id, tokens: Number(v) }), later: "It is saved, and Basalt takes it when the user starts Basalt again, which only they can do. Tell them so and end your work now" };
  }
  if (!info?.installed.length) return always;
  return { ...always, "speech model": { now: () => info.active, can: () => info.installed.map((value) => ({ value, label: VOICE_NAMES[value] ?? value })), set: (v) => chooseVoice(v) } };
}
export function pickValue(can: { value: string; label: string }[], value: string) {
  const want = same(value), found = can.find((c) => same(c.value) === want || same(c.label) === want);
  if (!found) throw `It can be ${can.map((c) => c.value).join(", ")}.`;
  return found;
}

const SORTS: Record<string, string> = { pin: "Pin", unpin: "Unpin", archive: "Archive", bring_back: "Bring back" };
const DEEDS: Record<string, (a: any) => string | Promise<string>> = {
  ...lessonDeeds(tell),
  chats: (a) => {
    const found = listed(a.archived === true).filter((s) => same(s.title).includes(same(a.search ?? "")));
    if (!found.length) return a.search ? "No chat has that in its name." : a.archived ? "The archive is empty." : "There is no chat yet.";
    return found.slice(0, 30).map((s) => `${s.title}${s.id === state.active ? " (open)" : ""}${settings.pinned.includes(s.id) ? " (pinned)" : ""}${s.turn ? " (at work)" : ""}`).join("\n") + (found.length > 30 ? `\nand ${found.length - 30} more` : "");
  },
  new_chat: async (a) => {
    const from = state.active, message = String(a.message ?? "").trim(), name = String(a.name ?? "").trim();
    newSession();
    if (message) {
      await submit(message);
      if (name && state.active && state.active !== from) await rename(state.active, name);
    }
    tell("Started a new chat", () => { if (from && state.sessions[from]) return open(from); });
    return message ? "The new chat is open and at work on the message. Say so in one short sentence and stop here." : "A new chat is open and takes what the user says next. Say so in one short sentence and stop here.";
  },
  open_chat: async (a) => {
    const from = state.active, to = pickByName(listed(), String(a.name ?? ""));
    if (to.id === from) return `${to.title} is open already.`;
    await open(to.id);
    tell(`Opened ${to.title}`, () => { if (from && state.sessions[from]) return open(from); else newSession(); });
    return `${to.title} is open and takes what the user says next. Stop here.`;
  },
  rename_chat: async (a) => {
    const to = String(a.to ?? "").replace(/\s+/g, " ").trim().slice(0, 120), s = a.name ? pickByName(listed(), String(a.name)) : asker();
    if (!to) throw "The new name is missing.";
    if (!s) throw "No chat is open.";
    const old = s.title, id = s.id;
    await rename(id, to);
    if (state.sessions[id]?.title !== to) throw state.sessions[id]?.error || "It kept its name.";
    tell(`Renamed ${old} to ${to}`, () => rename(id, old));
    return `Renamed ${old} to ${to}.`;
  },
  sort_chat: (a) => {
    const what = String(a.do ?? ""), back = what === "bring_back", me = asker(), name = String(a.name ?? "").trim();
    if (!Object.hasOwn(SORTS, what)) throw `It can be ${Object.keys(SORTS).join(", ")}.`;
    if (back && !name) throw "Which chat is missing. The tool chats lists the archive.";
    if (back && !listed(true).length) throw "The archive is empty.";
    const s = name ? pickByName(listed(back), name) : me;
    if (!s) throw "No chat is open.";
    const { id, title } = s, pinned = settings.pinned.includes(id), was = state.active === id;
    if (what === "pin" || what === "unpin") {
      const on = what === "pin";
      if (pinned === on) return `${title} is ${on ? "pinned already" : "not pinned"}.`;
      pin(id, on);
      tell(`${on ? "Pinned" : "Unpinned"} ${title}`, () => pin(id, !on));
      return `${on ? "Pinned" : "Unpinned"} ${title}. The user can undo it.`;
    }
    // As in the list of chats, one at work stays where it can be seen. The chat that asks is always at work, and about to end.
    if (!back && s.turn && id !== me?.id) throw `${title} is at work, so it was not archived. That goes once its work is done.`;
    archive(id, !back);
    // Whoever began something else meanwhile stays there.
    tell(`${back ? "Brought back" : "Archived"} ${title}`, () => { archive(id, back); if (was && !state.active) return open(id); });
    return back ? `${title} is back in the list of chats. The user can undo it.` : `Archived ${title}. The user can undo it.${was ? " A new chat is open and takes what the user says next. Say so in one short sentence and stop here." : ""}`;
  },
  settings: async (a) => {
    const all = await offered();
    if (!a.value) return Object.entries(all).filter(([name]) => !a.name || same(name) === same(a.name)).map(([name, c]) => `${name}: ${c.now() || "its own choice"}. Can be ${c.can().map((v) => (v.label.toLowerCase() === v.value ? v.value : `${v.value} (${v.label})`)).join(", ")}`).join("\n") || `There is no such setting for you. There are: ${Object.keys(all).join(", ")}.`;
    const name = Object.keys(all).find((n) => same(n) === same(String(a.name ?? "")));
    if (!name) throw `You cannot change that. You can change: ${Object.keys(all).join(", ")}. All others are for the user, in Settings.`;
    const c = all[name], wanted = Number(String(a.value).replace(/[,\s_]|tokens/gi, "").replace(/k$/i, "000"));
    const free = c.number && wanted > 0 ? String(c.number(wanted)) : "";
    const to = free ? { value: free, label: `${Number(free).toLocaleString("en-US")} tokens` } : pickValue(c.can(), String(a.value)), was = c.now(), shown = { ...settings.readout };
    if (to.value === was) return `${name} is ${was} already.`;
    await c.set(to.value);
    // Turning the chat on turns the numbers on with it, so both go back together.
    tell(`${name[0].toUpperCase()}${name.slice(1)}: ${to.label}`, () => (name.startsWith("on-screen") ? change("readout", { on: shown.on, feed: shown.feed, corner: shown.corner, place: shown.place }) : c.set(was)));
    if (c.later) {
      const then = String(a.then ?? "").trim(), s = asker();
      if (then && s) goOnAfter(s.id, then);
      return `${name} is ${to.value} from the next start on. ${c.later}.${then && s ? " Your work goes on by itself after that." : ""}`;
    }
    return `${name} is now ${to.value}${name === "thinking" ? ", from the next message on" : ""}. The user can undo it.`;
  },
  ...deeds(tell),
};

DEEDS.undo = async (a) => {
  const s = asker();
  if (!s) throw "No chat is open.";
  await refreshKept();
  const all = requests(kept().turns, s.id, turnsOf(s.items)), nothing = `There is nothing to undo in this chat.${kept().on ? "" : " Keeping copies is off in Settings, so your work on files cannot be undone."}`;
  if (a.list) return all.slice(0, 12).map((g, n) => `${n + 1}. ${inShort(g)}`).join("\n") || nothing;
  const job = a.job === true ? jobOf(s) : undefined;
  if (a.job === true && !job) return "There is no long job in this chat. Without job this tool undoes the last request.";
  const chosen = job ? jobRequests(kept().turns, s.id, turnsOf(s.items), job.job, job.last) : all.slice(0, Math.max(1, Math.round(Number(a.requests) || 1)));
  const turns = chosen.flat().map((k) => k.turn), before = asked.get(s.id);
  if (!turns.length) return job ? "There is nothing to undo in the last long job." : nothing;
  const anyway = a.anyway === true;
  if (anyway && !(before?.turns === turns.join() && said(s) > before.said)) throw "Nothing was done. Ask the user first, and wait for their answer.";
  asked.delete(s.id);
  const r = await undoWork(turns, anyway);
  if (!r) throw notice()?.words ?? "It could not be undone.";
  if (r.asks.length) asked.set(s.id, { turns: turns.join(), said: said(s) });
  return told(r).full;
};

/** What the model does with Tephra, in words. */
export function onOwn(tool: string, a: any = {}): string {
  switch (tool) {
    case "chats": return "Look at your chats";
    case "new_chat": return "Start a new chat";
    case "open_chat": return `Open the chat ${a.name ?? ""}`;
    case "rename_chat": return `Name the chat ${a.to ?? ""}`;
    case "sort_chat": return `${SORTS[a.do] ?? "Sort"} ${a.name ? `the chat ${a.name}` : "this chat"}`;
    case "undo": return a.list ? "Look at what can be undone" : "Put files back";
    case "settings": return a.value ? `Set ${a.name} to ${a.value}` : "Look at Tephra's settings";
    default: return onSchedule(tool, a) || (onLesson(tool, a) ?? `Use ${tool}`);
  }
}

/** Carries out what the model asks for, one after another. */
export function listenToModel() {
  const wishes = new Channel<{ id: string; tool: string; args: any }>();
  let last: Promise<unknown> = refreshKept();
  createRoot(noteJobs);
  wishes.onmessage = ({ id, tool, args }) => {
    last = last.then(async () => {
      let words = "", failed = false;
      try {
        if (!Object.hasOwn(DEEDS, tool)) throw `There is no tool named ${tool}.`;
        // A task has no such tools. Should one reach them all the same, it could start a chat that nothing holds back.
        const by = asker();
        if (by && isAlone(by.id)) throw "A scheduled task cannot change Tephra. That is for the user.";
        words = await DEEDS[tool](args ?? {});
      } catch (e) { words = sentence(e); failed = true; }
      await invoke("own_answer", { id, words, failed }).catch((e) => console.warn(e));
    });
  };
  listenToWatch().catch((e) => console.warn(e));
  return invoke("own_listen", { wishes });
}
