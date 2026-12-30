// What the model may do with Tephra itself when the user asks for it by voice or in the chat. The words come from own.rs.
// Everything it changes shows for a while with an Undo button. Full access, administrator rights, sharing the mouse, linking
// phones and removing chats are not here, so that a misheard sentence or words on a page can never switch them.
import { Channel, invoke } from "./bridge";
import { createSignal } from "solid-js";
import { change, clampTokens, compactLimit, CORNERS, most, settings, VIEWS } from "./settings";
import { choose, current, currentModel, goOnAfter, newSession, open, rename, restartSoon, type Session, sentence, state, submit } from "./store";
import { SPEAKS } from "./speak";
import { chooseVoice, refreshVoice, VOICE_NAMES } from "./voice";

type Done = { words: string; undo: () => unknown };
const [notice, setNotice] = createSignal<Done | null>(null);
export { notice };
let hides = 0;
export const hideNotice = () => { clearTimeout(hides); setNotice(null); };
function tell(words: string, undo: () => unknown) {
  hideNotice();
  setNotice({ words, undo });
  hides = window.setTimeout(hideNotice, 15_000);
}
export const undo = () => { const n = notice(); hideNotice(); Promise.resolve(n?.undo()).catch((e) => console.warn(e)); };

/** The chat whose model asks. */
const asker = (): Session | undefined => {
  const works = Object.values(state.sessions).filter((s) => s.turn);
  return works.find((s) => s.items.some((i) => i.type === "mcpToolCall" && i.server === "tephra" && i.status === "inProgress")) ?? works.find((s) => s.id === state.active) ?? works[0] ?? current();
};
const listed = () => Object.values(state.sessions).filter((s) => !s.hidden && !settings.archived.includes(s.id)).sort((a, b) => b.updated - a.updated);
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

const DEEDS: Record<string, (a: any) => string | Promise<string>> = {
  chats: (a) => {
    const found = listed().filter((s) => same(s.title).includes(same(a.search ?? "")));
    if (!found.length) return "No chat has that in its name.";
    return found.slice(0, 30).map((s) => `${s.title}${s.id === state.active ? " (open)" : ""}${s.turn ? " (at work)" : ""}`).join("\n") + (found.length > 30 ? `\nand ${found.length - 30} more` : "");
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
};

/** What the model does with Tephra, in words. */
export function onOwn(tool: string, a: any = {}): string {
  switch (tool) {
    case "chats": return "Look at your chats";
    case "new_chat": return "Start a new chat";
    case "open_chat": return `Open the chat ${a.name ?? ""}`;
    case "rename_chat": return `Name the chat ${a.to ?? ""}`;
    case "settings": return a.value ? `Set ${a.name} to ${a.value}` : "Look at Tephra's settings";
    default: return `Use ${tool}`;
  }
}

/** Carries out what the model asks for, one after another. */
export function listenToModel() {
  const wishes = new Channel<{ id: string; tool: string; args: any }>();
  let last: Promise<unknown> = Promise.resolve();
  wishes.onmessage = ({ id, tool, args }) => {
    last = last.then(async () => {
      let words = "", failed = false;
      try {
        if (!Object.hasOwn(DEEDS, tool)) throw `There is no tool named ${tool}.`;
        words = await DEEDS[tool](args ?? {});
      } catch (e) { words = sentence(e); failed = true; }
      await invoke("own_answer", { id, words, failed }).catch((e) => console.warn(e));
    });
  };
  return invoke("own_listen", { wishes });
}
