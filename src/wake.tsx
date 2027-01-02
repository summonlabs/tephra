// Starts hands-free when somebody says "Tephra". The start of what is said is read by a small speech model on the processor, and only if
// that hears the name does the large one check it. Sound that was no call is forgotten at once.
import { createEffect, createSignal, onCleanup, Show, untrack } from "solid-js";
import { createStore } from "solid-js/store";
import { Channel, invoke, WEB } from "./bridge";
import { CALLS, called, starts, worth, greets } from "./call";
import { hearing } from "./hearing";
import { joined, type Mic, openMic, RATE } from "./mic";
import { Tool } from "./parts";
import { change, settings } from "./settings";
import { sentence } from "./store";
import { type Head, refreshVoice, voice } from "./voice";

export const WAKE_SIZE = 35_466_912;
export const [wake, set] = createStore({
  /** Whether the small model is on this PC. */
  here: false, getting: false, done: 0, problem: "",
  /** Listening for the name, or leaving the microphone to the programs in `by`. */
  state: "" as "" | "waiting" | "away", by: [] as string[],
});

const refresh = () => invoke<boolean>("wake_here").then((here) => set("here", here)).catch(() => {});
export async function getWake() {
  if (wake.getting) return;
  set({ getting: true, done: 0, problem: "" });
  const progress = new Channel<[number, number]>();
  progress.onmessage = ([done]) => set("done", done);
  await invoke("wake_download", { progress }).catch((e) => set("problem", sentence(e)));
  await refresh();
  set("getting", false);
}
export const removeWake = () => invoke("wake_remove").catch((e) => set("problem", sentence(e))).then(refresh);

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
/** Whether the microphone is open here, for whatever. The taskbar and the icon beside the clock show it, as the window may be out of sight. */
const open = () => wake.state === "waiting" || voice.stage === "listening";
/** Other programs that are using a microphone now, which mostly means a call. The sign is set again each time, as Windows forgets it when
 *  the window comes back from beside the clock. */
const others = async () => (await invoke<string[]>("mic_users", { sign: untrack(open) }).catch(() => [])).filter((name) => !settings.wake.beside.includes(name));

/** What the small model wrote last, and the large one, if it was asked. */
let said = "", sure = "";
/** Both models have to hear the name: the small one is quick and mistakes words for it, the large one is sure. In a loud room only the large
 *  one is asked. */
async function isCall(sound: Float32Array[], sofar: () => Float32Array[], loud: boolean): Promise<boolean> {
  const first = joined(sound);
  if (first.length < RATE / 3) return false;
  sure = "";
  said = loud ? "" : await invoke<string>("wake_text", first.buffer);
  if (!loud && !worth(said)) return false;
  sure = await invoke<string>("voice_text", joined(sofar()).buffer, { headers: { language: navigator.language.split("-")[0] } });
  return called(sure) >= 0;
}

/** Listens until it is told to stop or somebody calls. The microphone then goes on to hands-free without a gap. */
function wait(start: (head: Head) => void): () => void {
  let on = true, mic: Mic | null = null;
  const shut = () => { mic?.close(); mic = null; };
  const listen = async () => {
    const voiced = hearing(CALLS, true), ear = starts(voiced);
    const own: Mic = await openMic((piece) => {
      const sound = ear.take(piece);
      if (sound) read(sound);
    }, () => { if (mic === own) shut(); });
    const read = async (sound: Float32Array[]) => {
      const yes = await isCall(sound, () => ear.parts, voiced.loud).catch((e) => { set("problem", sentence(e)); return false; });
      // A call that began in another program since the last look goes first.
      if (!yes || (await others()).length || !on || mic !== own || voice.stage) return ear.no(!yes && greets(said, sure));
      const head: Head = { mic: own, parts: [...ear.parts], voiced, others };
      own.hear = (piece) => { voiced.take(piece); head.parts.push(piece); };
      mic = null;
      start(head);
    };
    if (on) mic = own; else own.close();
  };
  (async () => {
    while (on) {
      const by = await others();
      if (!on) return;
      if (by.length) { shut(); set({ state: "away", by }); }
      else if (mic) set({ state: "waiting", by: [] });
      else try { await listen(); if (on) set({ state: "waiting", by: [], problem: "" }); }
      catch { if (on) set({ state: "", by: [], problem: "Tephra cannot listen for its name, as the microphone could not be started." }); }
      await pause(2000);
    }
  })();
  return () => { on = false; shut(); set({ state: "", by: [] }); invoke("wake_release").catch(() => {}); };
}

/** Listens for the name whenever that is switched on and the microphone is not used here for anything else. */
export function waitForCall(start: (head: Head) => Promise<unknown>) {
  if (WEB) return;
  refresh();
  if (settings.wake.on) refreshVoice();
  createEffect(() => { invoke("mic_users", { sign: open() }).catch(() => {}); });
  const [taken, setTaken] = createSignal(false);
  createEffect(() => {
    if (!settings.wake.on || !wake.here || !voice.info?.ready || voice.stage || taken()) return;
    onCleanup(untrack(() => wait(async (head) => {
      setTaken(true);
      try { await start(head); } finally { head.mic.close(); setTaken(false); }
    })));
  });
}

/** Beside the message box, for as long as the microphone is on for this. */
export const WakeSign = () => (
  <Show when={wake.state && !voice.stage}>
    <span class="hint">{wake.state === "waiting" ? "Mic on: say “Tephra”" : `Not listening: ${wake.by[0]} is using the mic`}</span>
    <Tool icon="close" label="Stop listening for “Tephra”" onClick={() => change("wake", "on", false)} />
  </Show>
);
