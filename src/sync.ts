// Keeps browsers and phones showing what the window shows. The window cuts its state into parts and gives out those that
// changed; a device puts them into the same stores, so every screen works as it does in the window.
import { batch, createEffect, createMemo, createRoot, createSignal, mapArray, onCleanup, untrack } from "solid-js";
import { reconcile } from "solid-js/store";
import { ask, deeds, invoke } from "./bridge";
import { computer, set as setComputer } from "./computer";
import { OWN, put, settings } from "./settings";
import { canUndoEdit, current, sentCount, set, setSentCount, setUndo, state } from "./store";
import { set as setUpdate, update } from "./update";

// ---- In the window

/** Of a long chat only the end is given out, and more when a device asks for it. */
const STEP = 200;
const [reach, setReach] = createSignal(2 * STEP);
deeds.earlier = () => void setReach((n) => n + 2 * STEP);
/** What only this window needs to know. */
const PRIVATE = new Set<string>([...OWN, "moved", "ids", "tray", "remote", "phone", "devices", "tasks"]);

/** Starts giving out parts. Returns what ends it. */
export function share(): () => void {
  let parts: Record<string, string> = {}, gone = new Set<string>(), due = 0;
  const send = () => {
    due = 0;
    invoke("remote_put", { parts, gone: [...gone] });
    parts = {}; gone = new Set();
  };
  // A fast model changes its answer many times a second; a phone needs only some of those.
  const soon = () => { due ||= window.setTimeout(send, 80); };
  const part = (name: string, read: () => unknown) => {
    let last = "";
    createEffect(() => {
      const now = JSON.stringify(read());
      if (now === last) return;
      last = now;
      parts[name] = now; gone.delete(name);
      soon();
    });
    onCleanup(() => { delete parts[name]; gone.add(name); soon(); });
  };
  return createRoot((end) => {
    part("base", () => ({ phase: state.phase, message: state.message, model: state.model, effort: state.effort, mode: state.mode, folder: state.folder,
      chats: state.chats, fresh: state.fresh, active: state.active, approvals: state.approvals, restart: state.restart }));
    part("models", () => state.models);
    part("live", () => ({ reading: state.reading, prefilled: state.prefilled, speed: state.speed }));
    part("basalt", () => state.basalt);
    part("extra", () => ({ undo: canUndoEdit(), sent: sentCount() }));
    part("settings", () => Object.fromEntries(Object.entries(settings).filter(([k]) => !PRIVATE.has(k))));
    part("computer", () => ({ ...computer }));
    part("update", () => ({ ...update }));
    const ids = createMemo(() => Object.keys(state.sessions), [], { equals: (a, b) => a.length === b.length && a.every((x, n) => x === b[n]) });
    part("sessions", ids);
    const heads = mapArray(ids, (id) => part(`s/${id}`, () => {
      const s = state.sessions[id];
      // Which steps a chat has comes with the parts below, and only for the one that is open.
      return s && Object.fromEntries(Object.entries(s).filter(([k]) => k !== "items"));
    }));
    createEffect(heads);
    createEffect(() => { state.active; setReach(2 * STEP); });
    const start = createMemo(() => Math.max(0, Math.ceil(((current()?.items.length ?? 0) - reach()) / STEP) * STEP));
    part("items", () => ({ chat: state.active, start: start(), length: current()?.items.length ?? 0 }));
    const places = createMemo(() => Array.from({ length: Math.max(0, (current()?.items.length ?? 0) - start()) }, (_, n) => start() + n));
    createEffect(mapArray(places, (n) => part(`i/${n}`, () => current()?.items[n])));
    return () => { clearTimeout(due); end(); };
  });
}

// ---- In a browser

export const [link, setLink] = createSignal<{ is: "wait" | "number" | "on" | "lost"; number?: string; until?: number }>({ is: "wait" });
/** How many steps of the open chat are not here yet. */
export const [before, setBefore] = createSignal(0);

const have = new Map<string, string>();
function take(parts: Record<string, unknown>, anew: boolean) {
  if (anew) have.clear();
  for (const [name, value] of Object.entries(parts)) if (name.startsWith("i/")) have.set(name, JSON.stringify(value));
  const get = (name: string) => parts[name] as any;
  batch(() => {
    if (get("sessions")) for (const id of Object.keys(untrack(() => state.sessions))) if (!get("sessions").includes(id)) set("sessions", id, undefined!);
    for (const [name, value] of Object.entries(parts)) {
      if (!name.startsWith("s/") || !value) continue;
      const id = name.slice(2), s = value as any;
      if (state.sessions[id]) for (const [k, v] of Object.entries(s)) set("sessions", id, k as any, v !== null && typeof v === "object" ? reconcile(v) as any : v);
      else set("sessions", id, { ...s, items: [] });
    }
    if (get("base")) { const { approvals, ...rest } = get("base"); set(rest); set("approvals", reconcile(approvals)); }
    if (get("models")) set("models", reconcile(get("models")));
    if (get("live")) set(get("live"));
    if (get("basalt")) set("basalt", get("basalt"));
    if (get("settings")) for (const [k, v] of Object.entries(get("settings"))) put(k as any, v as any);
    if (get("computer")) setComputer(get("computer"));
    if (get("update")) setUpdate(get("update"));
    if (get("extra")) { setUndo(get("extra").undo); if (get("extra").sent !== sentCount()) setSentCount(get("extra").sent); }
    const all = get("items");
    if (all) span = all;
    const { chat, start, length } = span;
    if (!chat || !state.sessions[chat]) return void setBefore(0);
    setBefore(start);
    if (all) {
      const list = [];
      for (let n = start; n < length; n++) { const text = have.get(`i/${n}`); if (text && text !== "null") list.push(JSON.parse(text)); }
      set("sessions", chat, "items", reconcile(list, { key: "id" }));
    } else for (const [name, value] of Object.entries(parts))
      if (name.startsWith("i/") && value) set("sessions", chat, "items", Number(name.slice(2)) - start, reconcile(value as any));
  });
}
let span = { chat: null as string | null, start: 0, length: 0 };

/** Asks for news as long as the page is open. The answer comes when there is some. */
export async function follow() {
  // Each time the page is opened it links with another number.
  const page = crypto.getRandomValues(new Uint32Array(1))[0];
  for (let since = 0, run = ""; ;) {
    try {
      const r = await ask(`/state?since=${since}&run=${run}&page=${page}`);
      if (r.status === 401) {
        const { number, left } = await r.json();
        setLink({ is: "number", number, until: Date.now() + left * 1000 });
        since = 0;
        await new Promise((done) => setTimeout(done, 1200));
        continue;
      }
      if (!r.ok) throw new Error(String(r.status));
      const news = await r.json();
      const anew = news.run !== run || since === 0;
      ({ version: since, run } = news);
      take(news.parts, anew);
      setLink({ is: "on" });
    } catch (e) {
      console.warn("no news", e);
      if (link().is !== "number" || Date.now() > link().until!) setLink({ is: "lost" });
      since = 0;
      await new Promise((done) => setTimeout(done, 1500));
    }
  }
}
