// Talking instead of typing: records the microphone and turns it into text on this PC.
import { Channel, invoke } from "@tauri-apps/api/core";
import { createStore } from "solid-js/store";
import { sentence } from "./store";

export type Stage = "" | "offer" | "download" | "listening" | "writing";
export const [voice, set] = createStore({ stage: "" as Stage, done: 0, total: 0, seconds: 0, level: 0, wave: [] as number[], problem: "" });
export const speaking = () => voice.stage === "listening" || voice.stage === "writing";

/** The model wants 16,000 samples a second. */
const RATE = 16_000;
/** Past this length the start of a recording is settled, so that each new reading stays quick. */
const LONG = 20 * RATE;
/** How many moments of sound the wave shows. */
const WAVE = 32;
/** Shows the words so far, replacing the ones it showed before. */
type Write = (words: string) => void;

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
const joined = (parts: Float32Array[]) => {
  const all = new Float32Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { all.set(p, at); at += p.length; }
  return all;
};

/** The middle of the quietest 0.3 seconds after the first 8, which is where one word ends and the next has not begun. */
function quietest(sound: Float32Array): number {
  const size = 0.3 * RATE, step = size / 4;
  let best = Infinity, at = sound.length;
  for (let i = 8 * RATE; i + size <= sound.length; i += step) {
    let loud = 0;
    for (let n = i; n < i + size; n++) loud += sound[n] * sound[n];
    if (loud < best) { best = loud; at = i + size / 2; }
  }
  return at;
}

let end: ((write: boolean) => void) | null = null;

async function listen(begin: () => Write) {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } });
  const context = new AudioContext({ sampleRate: RATE });
  const from = context.createMediaStreamSource(stream), ear = context.createScriptProcessor(1024, 1, 1);
  let parts: Float32Array[] = [], hush = 0.01, peak = 0.02, heard = 0;
  ear.onaudioprocess = (e) => {
    const sound = e.inputBuffer.getChannelData(0).slice();
    parts.push(sound);
    const loud = Math.sqrt(sound.reduce((n, x) => n + x * x, 0) / sound.length);
    // Measured between this room's silence and this voice at its loudest, so a quiet microphone moves the wave as much as a loud one.
    hush = Math.min(loud, hush * 1.01 + 1e-5);
    // The first half second holds the click of the key that started this, so it neither shows nor counts.
    if (++heard <= 8) return;
    // A single knock moves the measure only a little, and speech at its usual loudness stays below the top.
    peak = Math.max(loud > peak ? peak + (loud - peak) * 0.3 : peak * 0.99, hush * 6, 0.002);
    const now = Math.min(1, Math.max(0, (loud - hush * 2) / (peak * 1.3 - hush * 2)));
    // Rises at once and falls slowly, so the ripples follow the voice without flickering.
    set({ level: Math.max(now, voice.level * 0.85), wave: [...voice.wave, now].slice(-WAVE) });
  };
  from.connect(ear);
  ear.connect(context.destination);

  const write = begin();
  let settled = "", shown = "", on = true, keep = false;
  const text = (sound: Float32Array) => (sound.length < RATE / 3 ? Promise.resolve("") : invoke<string>("voice_text", sound.slice().buffer, { headers: { language: navigator.language.split("-")[0] } }));
  const read = async () => {
    const count = parts.length;
    let sound = joined(parts);
    if (sound.length > LONG) {
      const cut = quietest(sound);
      settled = [settled, await text(sound.subarray(0, cut))].filter(Boolean).join(" ");
      sound = sound.slice(cut);
      parts.splice(0, count, sound);
    }
    const words = [settled, await text(sound)].filter(Boolean).join(" ");
    if (words !== shown) write((shown = words));
  };

  set({ stage: "listening", seconds: 0, level: 0, wave: Array(WAVE).fill(0) });
  const clock = setInterval(() => set("seconds", voice.seconds + 1), 1000);
  const ended = new Promise<void>((done) => { end = (write) => { on = false; keep = write; done(); }; });
  // Reads again and again while you speak. A reading that fails here is made up for by the last one.
  const live = (async () => { while (on) { await read().catch(() => {}); if (on) await Promise.race([pause(350), ended]); } })();
  await ended;
  end = null;
  clearInterval(clock);
  ear.onaudioprocess = null;
  stream.getTracks().forEach((t) => t.stop());
  context.close();
  set({ stage: "writing", level: 0 });
  await live;
  if (!keep) write("");
  else try {
    await read();
    if (!shown) set("problem", "No words were heard.");
  } catch (e) {
    set("problem", sentence(e));
  }
  set("stage", "");
}

/** Ends a recording; its words stay unless it is thrown away. */
export const finish = (write = true) => end?.(write);

let starting = false;
/** The mic button: starts listening, or stops. Words appear while you speak. */
export async function talk(begin: () => Write) {
  if (voice.stage === "listening") return finish();
  if (voice.stage === "offer") return void set("stage", "");
  if (voice.stage || starting) return;
  starting = true;
  set("problem", "");
  try {
    if (await invoke<boolean>("voice_ready")) await listen(begin); else set("stage", "offer");
  } catch (e: any) {
    set("problem", e?.name === "NotFoundError" ? "No microphone was found." : e?.name === "NotAllowedError" ? "Windows is not letting Tephra use the microphone." : e?.name === "NotReadableError" ? "The microphone could not be started." : sentence(e?.message ?? e));
  }
  starting = false;
}

export async function getVoice() {
  set({ stage: "download", done: 0, total: 0, problem: "" });
  const progress = new Channel<[number, number]>();
  progress.onmessage = ([done, total]) => set({ done, total });
  await invoke("voice_download", { progress }).catch((e) => set("problem", sentence(e)));
  set("stage", "");
}
export const quiet = () => set("problem", "");
