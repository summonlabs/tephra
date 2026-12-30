// Letting the model see and use this PC, through the Windows controller of NVIDIA NOCA.
import { Channel, far, invoke } from "./bridge";
import { createStore } from "solid-js/store";
import { change, settings } from "./settings";
import { rateTracker } from "./rate";
import { connect, hasTools, idle, restartSoon, sentence } from "./store";

export const [computer, set] = createStore({ stage: "" as "" | "offer" | "download", done: 0, total: 0, rate: 0, problem: "", hidden: "" });

/** Looks whether the model works in a window the user minimized. */
export async function lookHidden() {
  const title = (await invoke<string | null>("computer_hidden").catch(() => null)) ?? "";
  if (title !== computer.hidden) set("hidden", title);
}

/** The tools look at the switch before every action, so it works at once, also in the middle of a piece of work. */
async function use(on: boolean) {
  await invoke("computer_switch", { on });
  change("computer", on);
  // Only after the first download does Codex still have to learn about the tools, which it does when it starts.
  if (on && !hasTools()) { if (idle()) connect(); else restartSoon(); }
}

export const switchComputer = far("switchComputer", async () => {
  set("problem", "");
  if (settings.computer) return use(false).catch((e) => set("problem", sentence(e)));
  if (computer.stage === "offer") return set("stage", "");
  if (computer.stage) return;
  try {
    if (await invoke<boolean>("computer_ready")) await use(true); else set("stage", "offer");
  } catch (e) {
    set("problem", sentence(e));
  }
});

export const getComputer = far("getComputer", async () => {
  set({ stage: "download", done: 0, total: 0, rate: 0, problem: "" });
  const progress = new Channel<[number, number]>();
  const track = rateTracker();
  progress.onmessage = ([done, total]) => set({ done, total, rate: track(done) });
  try {
    await invoke("computer_download", { progress });
    await use(true);
  } catch (e) {
    set("problem", sentence(e));
  }
  set({ stage: "", rate: 0 });
});

/** What the model is doing on the screen, or wants to do, in words. */
export function onScreen(tool: string, a: any = {}): string {
  const short = (s: unknown) => { const t = String(s ?? "").replace(/\s+/g, " ").trim(); return t.length > 160 ? `${t.slice(0, 160)}…` : t; };
  const where = a.window ? ` in ${short(a.window)}` : "";
  switch (tool) {
    case "see": return "Look at the screen";
    case "work_in": return `Work in ${short(a.window) || "one window"}`;
    case "window": return a.screen || a.width || a.x !== undefined || a.y !== undefined ? `Place the window of ${short(a.window)}` : `Open ${short(a.window)}`;
    case "wait": return "Wait until something changes";
    case "wait_and_press": return `Wait, and press ${short((a.buttons ?? []).join(" or "))} whenever it shows up`;
    case "click": return `${a.button === "right" ? "Right-click" : a.count > 1 ? "Double-click" : "Click"} ${short(a.what) || "the screen"}`;
    case "type": return `Type “${short(a.text)}”${where}`;
    case "press": return `Press ${short(a.keys)}${where}`;
    case "scroll": return `Scroll ${short(a.direction)}`;
    case "controls": return "Read what is in the window";
    case "use_control": return a.value !== undefined ? `Put “${short(a.value)}” into ${short(a.name)}` : `Use ${short(a.name)}`;
    case "point_out": return "Point something out on the screen";
    case "move": return "Move the mouse";
    case "drag": return "Drag with the mouse";
    case "steps": return (a.steps ?? []).map((s: any) => s.do === "use" ? onScreen("use_control", { name: s.name ?? s.what, value: s.text ?? s.value }) : onScreen(s.do, s)).join(", then ");
    default: return `Use ${tool}`;
  }
}
