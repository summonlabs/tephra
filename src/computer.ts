// Letting the model see and use this PC, through the Windows controller of NVIDIA NOCA.
import { Channel, far, invoke } from "./bridge";
import { createStore } from "solid-js/store";
import { change, settings } from "./settings";
import { connect, idle, restartSoon, sentence } from "./store";

export const [computer, set] = createStore({ stage: "" as "" | "offer" | "download", done: 0, total: 0, problem: "" });

/** Codex learns about its tools only when it starts. */
function use(on: boolean) {
  change("computer", on);
  if (idle()) connect(); else restartSoon();
}

export const switchComputer = far("switchComputer", async () => {
  set("problem", "");
  if (settings.computer) return use(false);
  if (computer.stage === "offer") return set("stage", "");
  if (computer.stage) return;
  try {
    if (await invoke<boolean>("computer_ready")) use(true); else set("stage", "offer");
  } catch (e) {
    set("problem", sentence(e));
  }
});

export const getComputer = far("getComputer", async () => {
  set({ stage: "download", done: 0, total: 0, problem: "" });
  const progress = new Channel<[number, number]>();
  progress.onmessage = ([done, total]) => set({ done, total });
  try {
    await invoke("computer_download", { progress });
    use(true);
  } catch (e) {
    set("problem", sentence(e));
  }
  set("stage", "");
});

/** What the model is doing on the screen, or wants to do, in words. */
export function onScreen(tool: string, a: any = {}): string {
  const short = (s: unknown) => { const t = String(s ?? "").replace(/\s+/g, " ").trim(); return t.length > 160 ? `${t.slice(0, 160)}…` : t; };
  const where = a.window ? ` in ${short(a.window)}` : "";
  switch (tool) {
    case "see": return "Look at the screen";
    case "wait": return "Wait until something changes";
    case "wait_and_press": return `Wait, and press ${short((a.buttons ?? []).join(" or "))} whenever it shows up`;
    case "click": return `${a.button === "right" ? "Right-click" : a.count > 1 ? "Double-click" : "Click"} ${short(a.what) || "the screen"}`;
    case "type": return `Type “${short(a.text)}”${where}`;
    case "press": return `Press ${short(a.keys)}${where}`;
    case "scroll": return `Scroll ${short(a.direction)}`;
    case "move": return "Move the mouse";
    case "drag": return "Drag with the mouse";
    case "steps": return (a.steps ?? []).map((s: any) => onScreen(s.do, s)).join(", then ");
    default: return `Use ${tool}`;
  }
}
