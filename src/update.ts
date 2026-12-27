// Keeping Codex current: look for a release, and on the user's click download, test and switch to it.
import { Channel, far, invoke } from "./bridge";
import { createStore } from "solid-js/store";
import { connect, idle, loadedModel, sentence, state } from "./store";
import { rateTracker } from "./rate";
import { trial } from "./trial";

export type Step = "" | "offer" | "download" | "wait" | "test" | "done" | "failed";
export const [update, set] = createStore({
  version: "", latest: "", step: "" as Step, done: 0, total: 0, rate: 0, canGoBack: false,
  // What went wrong as a short full sentence, the technical reason behind it, and whether trying again could help.
  message: "", detail: "", retry: false,
});

const newer = (a: string, b: string) => {
  const x = a.split(/[.-]/).map(Number), y = b.split(/[.-]/).map(Number);
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i];
  return false;
};
const working = () => ["download", "wait", "test"].includes(update.step);
class Problem {
  constructor(readonly message: string, readonly detail = "", readonly retry = true) {}
}
const problem = (message: string) => (e: any): never => { throw new Problem(message, sentence(e)); };
const failed = (e: any) => {
  const p = e instanceof Problem ? e : new Problem("The update did not work.", sentence(e));
  set({ step: "failed", rate: 0, message: p.message, detail: p.detail, retry: p.retry });
};
const words = (e: any) => String(e?.message ?? e);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export async function lookForUpdate() {
  if (working() || update.step === "done") return;
  const info = await invoke<any>("engine_info").catch(() => null);
  if (!info) return;
  set({ version: info.version ?? "", canGoBack: info.canGoBack });
  const latest = await invoke<string>("engine_latest").catch(() => "");
  if (latest && !working() && !(latest in info.rejected) && (!info.version || newer(latest, info.version))) set({ latest, step: "offer" });
}

async function quiet() {
  while (!idle()) { set("step", "wait"); await sleep(1000); }
}

export const runUpdate = far("runUpdate", async () => {
  if (working()) return;
  const { latest, version } = update;
  set({ step: "download", done: 0, total: 0, rate: 0 });
  try {
    const progress = new Channel<[number, number]>();
    const track = rateTracker();
    progress.onmessage = ([done, total]) => set({ done, total, rate: track(done) });
    await invoke("engine_download", { version: latest, progress })
      .catch((e) => problem(/damaged/.test(words(e)) ? "The download was damaged." : "The download failed.")(e));
    set({ step: "test", rate: 0 });
    const models = await invoke<any>("basalt_models").catch(problem("Basalt is not running."));
    const model = loadedModel(models);
    if (!model) throw new Problem("Basalt has no model loaded.");
    const effort = state.effort || model.reasoning?.default_effort || "";
    const attempt = async (v: string | null) => {
      await quiet();
      set("step", "test");
      return trial(v, models, model.id, effort).then(() => "", words);
    };
    let wrong = await invoke("engine_check", { version: latest }).then(() => "", words);
    if (!wrong) {
      wrong = (await attempt(latest)) && (await attempt(latest));
      // If the Codex that works today fails the same test, the fault is not in the new one.
      if (wrong && version && (await attempt(null))) throw new Problem("The test could not run.", sentence(wrong));
    }
    if (wrong) {
      await invoke("engine_reject", { version: latest, reason: wrong });
      throw new Problem(`Codex ${latest} failed its test.${version ? ` Tephra stays on ${version}.` : ""}`, sentence(wrong), false);
    }
    await quiet();
    await invoke("engine_accept", { version: latest }).catch(problem("The update could not be saved."));
    set({ step: "done", version: latest, canGoBack: !!version });
    await connect();
  } catch (e) {
    failed(e);
  }
});

export const goBack = far("goBack", async () => {
  await quiet();
  try {
    await invoke("engine_go_back").catch((e) => { throw new Problem("Going back did not work.", sentence(e), false); });
    const info = await invoke<any>("engine_info");
    set({ step: "", version: info.version ?? "", canGoBack: false });
    await connect();
  } catch (e) {
    failed(e);
  }
});

export const dismiss = far("dismiss", () => set("step", ""));
