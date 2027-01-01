// What the user has chosen in Settings, kept between launches.
import { createStore, unwrap } from "solid-js/store";
import { far, WEB } from "./bridge";
import type { Task } from "./schedule";

export const VIEWS = [
  { value: "folded", label: "Folded", hint: "One line for the work; one click opens all of it." },
  { value: "messages", label: "Messages only", hint: "No activity at all." },
  { value: "quiet", label: "Quiet", hint: "Edits only, grouped." },
  { value: "compact", label: "Compact", hint: "Work and thoughts in closed rows, in order." },
  { value: "detailed", label: "Detailed", hint: "Commands and edits open, the rest grouped." },
  { value: "everything", label: "Everything", hint: "Every step on its own, all open." },
];
export const BAR = [
  { value: "speed", label: "Writing speed" }, { value: "cache", label: "Cache" }, { value: "context", label: "Context" },
  { value: "prefill", label: "Prefill speed" }, { value: "gpu", label: "GPU memory" },
] as const;

/** What can stand on the screen. */
export const NUMBERS: Record<string, string> = {
  doing: "What it is doing", speed: "Writing speed", cache: "Cache", context: "Context",
  prefill: "Prefill speed", read_time: "Prefill time", drafts: "Drafts taken", gpu: "GPU memory",
};
export const PRECISION = [
  { value: "0", label: "Whole (99%)" },
  { value: "1", label: "One decimal (99.9%)" },
  { value: "2", label: "Two decimals (99.95%)" },
] as const;
/** Floors percentages below 100% so partial cache hits never round up to 100%. */
export function fmtPct(ratio: number, decimals: number): string {
  const r = Math.max(0, Math.min(1, ratio));
  if (r >= 1) return "100%";
  const d = Math.max(0, Math.min(2, Math.trunc(decimals)));
  const scale = 10 ** d;
  const v = Math.min(100 - 1 / scale, Math.floor(r * 100 * scale) / scale);
  return `${v.toFixed(d)}%`;
}
export const CORNERS = [
  { value: "top-left", label: "Top left" }, { value: "top-right", label: "Top right" },
  { value: "middle-left", label: "Middle left" }, { value: "middle-right", label: "Middle right" },
  { value: "bottom-left", label: "Bottom left" }, { value: "bottom-right", label: "Bottom right" },
];

export const DEFAULTS = {
  view: "folded",
  /** Which number was typed decides what stays fixed when a model with another context length is loaded. */
  compactBy: "" as "" | "percent" | "tokens",
  compactAt: 0,
  bar: { speed: true, cache: true, context: true, prefill: true, gpu: false },
  precision: 0 as 0 | 1 | 2,
  /** The numbers in a corner of the screen, over other programs. `screen` is "used", "all" or a number. */
  readout: { on: false, corner: "top-right", screen: "used", aside: false, order: ["doing", "speed", "cache", "context", "prefill", "gpu", "read_time", "drafts"], off: ["read_time", "drafts"] as string[], columns: 1,
    /** The chat beside the numbers. Its size is in pixels on a screen 1080 high, its letters and its ground in percent. */
    feed: false, place: "" as "" | "above" | "below" | "left" | "right", wide: 420, high: 260, size: 100, shade: 60,
    /** Whether recordings show both, for a demo. The model then sees them as well. */
    recorded: false },
  /** Reads answers aloud while the user talks hands-free, with one of Windows' voices. The speed is in percent. */
  speak: { on: false, voice: "", rate: 110, volume: 100 },
  /** Starts hands-free when somebody says "Tephra". `beside` are programs that may use the microphone meanwhile without being a call. */
  wake: { on: false, beside: [] as string[] },
  checker: false,
  /** A job with a list goes on by itself after Basalt or Codex broke it off. */
  carryOn: false,
  /** Opens the session used last instead of the start screen. */
  reopen: false,
  /** The model's own mouse: whether it has one, and how its cursor looks. Without a name it has no tag. */
  pointer: { own: false, show: true, color: "#ff6a2b", outline: "#ffffff", name: "Tephra", size: 100, games: false,
    /** Whether it goes on in a window that is minimized. */
    unseen: true,
    /** Whether it may move the user's own mouse: in a window both use, and for programs that take nothing else. */
    share: false,
    /** Whether a click that cannot be taken back, such as Send or Delete, is shown first and waits a moment. */
    careful: true,
    /** Whether the monitor it works on has a glowing edge meanwhile. */
    border: true },
  /** Whether Tephra may watch while the user shows it a task, once they ask for it. */
  lessons: false,
  /** Lets the model see the screen and use the mouse and keyboard. */
  computer: false,
  brightness: 50,
  zoom: 100,
  /** Widths the panels were dragged to, or 0 for their own. */
  sidebar: 0,
  /** The list of chats is out of the way. */
  bare: false,
  /** Whether the panel beside the chat shows what was done for the last request (DidPanel.tsx). */
  did: true,
  panel: 0,
  address: "",
  /** Whether closing the window leaves Tephra running beside the clock. */
  tray: false,
  /** Whether Tephra can also be used from a browser on this PC. */
  remote: false,
  /** Whether devices the user allows may use it too, over the home network. */
  phone: false,
  /** The devices let in, each by the hash of its key. */
  devices: [] as { id: string; name: string; since: number }[],
  /** What Tephra does by itself at a time (`schedule.ts`). */
  tasks: [] as Task[],
  /** Sessions kept at the top of the list, and those folded away at its end. */
  pinned: [] as string[],
  archived: [] as string[],
  /** Sessions in the order they were dragged into. One that is not here is new, and comes before them. */
  order: [] as string[],
  /** The same for the folders between the pinned chats and the archive. */
  folders: [] as string[],
  /** Where the folder of a chat is now, if Codex knows it under another name, and the number Windows gives each folder. */
  moved: {} as Record<string, string>,
  ids: {} as Record<string, string>,
};
/** Up to 2.4.12 the chat was either beside the numbers or not. */
const besides = (r: any) => (r?.beside && !r.place ? { ...r, place: r.corner?.endsWith("left") ? "right" : "left" } : r);
/** Ensures newly added readout metrics appear at the end (and stay off by default) for existing users. */
const migrateReadout = (r: any) => {
  const base = { ...DEFAULTS.readout, ...besides(r) };
  if (!Array.isArray(r?.order)) return base;
  const order = r.order.filter((k: string) => k in NUMBERS);
  const off = new Set<string>(Array.isArray(r?.off) ? r.off : []);
  for (const k of DEFAULTS.readout.order) {
    if (!order.includes(k)) {
      order.push(k);
      if (DEFAULTS.readout.off.includes(k)) off.add(k);
    }
  }
  return { ...base, order, off: [...off] };
};
const saved = JSON.parse(localStorage.settings ?? "{}");
export const [settings, put] = createStore({ ...DEFAULTS, ...saved, bar: { ...DEFAULTS.bar, ...saved.bar }, readout: migrateReadout(saved.readout), pointer: { ...DEFAULTS.pointer, ...saved.pointer }, speak: { ...DEFAULTS.speak, ...saved.speak }, wake: { ...DEFAULTS.wake, ...saved.wake } });

/** What each device keeps for itself: how the chat looks there. */
export const OWN = ["view", "zoom", "brightness", "sidebar", "bare", "did", "panel"] as const;
/** What another device may not change. */
const LOCKED = ["lessons", "speak", "wake", "moved", "ids", "readout", "pointer", "tray", "remote", "phone", "devices", "tasks"];
const keep = (...args: any[]) => {
  (put as any)(...args);
  localStorage.settings = JSON.stringify(unwrap(settings));
};
const changeFar = far("change", (...args: any[]) => {
  const names = typeof args[0] === "string" ? [args[0]] : Object.keys(args[0] ?? {});
  if (names.some((n) => !(n in DEFAULTS) || LOCKED.includes(n) || (OWN as readonly string[]).includes(n))) throw new Error("That is set on the PC.");
  keep(...args);
});
export const change: typeof put = ((...args: any[]) => {
  // It shows at once, and the window's word follows.
  keep(...args);
  const names = typeof args[0] === "string" ? [args[0]] : Object.keys(args[0] ?? {});
  if (WEB && !names.every((n) => (OWN as readonly string[]).includes(n))) Promise.resolve(changeFar(...args) as unknown).catch((e) => console.warn(e));
}) as any;

/** Codex never waits past 90% of the context, and below this a session would do little but compact. */
export const LEAST = 16_000;
export const most = (context: number) => Math.floor(context * 0.9);
export const clampTokens = (n: number, context: number) => Math.round(Math.min(most(context), Math.max(Math.min(LEAST, most(context)), n)));

/** The token count to compact at, or null for Codex's own choice. */
export function compactLimit(context: number): number | null {
  if (!settings.compactBy || !context) return null;
  return clampTokens(settings.compactBy === "percent" ? (context * settings.compactAt) / 100 : settings.compactAt, context);
}
