// Talking instead of typing: records the microphone and turns it into text on this PC.
import { Channel, invoke, WEB } from "./bridge";
import { createStore } from "solid-js/store";
import { chatter, hearing, unfinished } from "./hearing";
import { sentence } from "./store";

export type Stage = "" | "offer" | "download" | "listening" | "writing";
export const [voice, set] = createStore({ stage: "" as Stage, free: false, done: 0, total: 0, seconds: 0, level: 0, wave: [] as number[], problem: "",
  /** What was heard so far and is not sent yet. */
  heard: "" });
export const speaking = () => voice.stage === "listening" || voice.stage === "writing";

/** The model wants 16,000 samples a second. */
const RATE = 16_000;
const PIECE = 1024;
/** Hands-free sends after this long without a voice, and waits longer when the words stop in the middle of a sentence. */
const wait = (words: string) => ((unfinished(words) ? 3 : 1.3) * RATE) / PIECE;
/** How much was said. A new reading may change a word or a comma without anything new being said. */
const size = (words: string) => words.replace(/[^\p{L}\p{N}]+/gu, "").length;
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

/** Turns sound of any rate into pieces of PIECE samples at the model's rate. Each sample is the mean of those it stands for. */
function resampled(rate: number): (sound: Float32Array) => Float32Array[] {
  if (rate === RATE) return (sound) => [sound.slice()];
  const step = rate / RATE;
  let piece = new Float32Array(PIECE), at = 0, sum = 0, n = 0, place = 0;
  return (sound) => {
    const out: Float32Array[] = [];
    for (const x of sound) {
      sum += x; n++; place++;
      if (place < step) continue;
      place -= step;
      piece[at++] = sum / n;
      sum = n = 0;
      if (at === PIECE) { out.push(piece); piece = new Float32Array(PIECE); at = 0; }
    }
    return out;
  };
}

let end: ((write: boolean) => void) | null = null;
let hurry = false;

async function listen(begin: () => Write, post: () => void, free: boolean) {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } });
  let context = new AudioContext({ sampleRate: RATE }), from: MediaStreamAudioSourceNode;
  // Some browsers take a microphone only at its own rate. The sound is then brought to the model's rate below.
  try { from = context.createMediaStreamSource(stream); } catch { context.close(); context = new AudioContext(); from = context.createMediaStreamSource(stream); }
  context.resume();
  const pieces = resampled(context.sampleRate), ear = context.createScriptProcessor(PIECE, 1, 1);
  const voiced = hearing();
  let parts: Float32Array[] = [], count = 0, more = () => {};
  ear.onaudioprocess = (e) => { for (const sound of pieces(e.inputBuffer.getChannelData(0))) hear(sound); };
  const hear = (sound: Float32Array) => {
    parts.push(sound);
    if (voiced.take(sound))
      // Rises at once and falls slowly, so the ripples follow the voice without flickering.
      set({ level: Math.max(voiced.level, voice.level * 0.85), wave: [...voice.wave, voiced.level].slice(-WAVE) });
    // Until somebody speaks, hands-free keeps only the last half second, so the first word is whole.
    if (free && !voiced.spoken) parts = parts.slice(-8);
    if (++count % 5 === 0) more();
  };
  from.connect(ear);
  ear.connect(context.destination);

  let write: Write | null = null, settled = "", shown = "", on = true, keep = false, whole = false, most = 0, grew = 0;
  const text = (sound: Float32Array) => (sound.length < RATE / 3 ? Promise.resolve("") : invoke<string>("voice_text", sound.slice().buffer, { headers: { language: navigator.language.split("-")[0] } }));
  const read = async () => {
    write ??= begin();
    const count = parts.length;
    let sound = joined(parts);
    if (sound.length > LONG) {
      const cut = quietest(sound);
      settled = [settled, await text(sound.subarray(0, cut))].filter(Boolean).join(" ");
      sound = sound.slice(cut);
      parts.splice(0, count, sound);
    }
    const words = [settled, await text(sound)].filter(Boolean).join(" ");
    if (words !== shown) { write((shown = words)); set("heard", words); }
  };

  hurry = false;
  set({ stage: "listening", free, seconds: 0, level: 0, wave: Array(WAVE).fill(0) });
  const clock = setInterval(() => set("seconds", voice.seconds + 1), 1000);
  const ended = new Promise<void>((done) => { end = (write) => { on = false; keep = write; done(); }; });
  // A microphone that is unplugged ends the recording, and what was said stays.
  stream.getTracks().forEach((t) => (t.onended = () => finish()));
  const over = () => hurry || voiced.silent >= wait(shown);
  // Reads again and again while you speak. A reading that fails here is made up for by the last one.
  const live = (async () => {
    while (on) {
      if (!free) await read().catch(() => {});
      else if (voiced.spoken) {
        const asked = hurry, voices = voiced.voices, hushed = voiced.silent >= 5, from = count;
        let failed = "";
        await read().catch((e) => { failed = sentence(e); });
        // New words after a reading that held them all mean somebody was still talking, too softly to be noticed.
        const added = size(shown) > most + 2;
        if (added) { most = size(shown); grew = from; }
        if (whole && added) voiced.silent = 0;
        // A reading holds every word if it began after the last one was spoken. It then goes out as soon as the pause is long enough.
        whole = !failed && hushed && voices === voiced.voices;
        // Noise in the room may sound like a voice for ever, but it adds no words.
        const stuck = !!shown && from - grew >= wait(shown) + RATE / PIECE;
        if (on && (stuck || (over() && (whole || asked || failed)))) {
          if (failed) set("problem", failed); else if (shown && !asked && chatter(shown)) (write as Write | null)?.(""); else if (shown) post();
          parts = parts.slice(-8); settled = shown = ""; set("heard", ""); most = 0; grew = count; write = null; whole = voiced.spoken = hurry = false;
        }
      } else if (hurry) { hurry = false; post(); }
      if (on) await Promise.race([new Promise<void>((r) => { more = r; }), ended]);
    }
  })();
  await ended;
  end = null;
  clearInterval(clock);
  ear.onaudioprocess = null;
  stream.getTracks().forEach((t) => t.stop());
  context.close();
  set({ stage: "writing", level: 0 });
  await live;
  if (!keep) (write as Write | null)?.("");
  else if (!free || voiced.spoken) try {
    await read();
    // A recording that caught nothing but an "oh" or a "hmm" leaves nothing behind.
    if (shown && chatter(shown)) (write as Write | null)?.("");
    if (!shown && !free) set("problem", "No words were heard.");
  } catch (e) {
    set("problem", sentence(e));
  }
  set({ stage: "", heard: "" });
}

/** Hands-free: sends what was said so far without waiting for the pause. */
export const sendSpoken = () => { hurry = true; };

/** Ends a recording; its words stay unless it is thrown away. */
export const finish = (write = true) => end?.(write);

let starting = false;
/** The mic button: starts listening, or stops. Words appear while you speak. Hands-free, the mic stays open and sends whenever you pause. */
export async function talk(begin: () => Write, post: () => void, free = false) {
  if (voice.stage === "listening") return finish();
  if (voice.stage === "offer") return void set("stage", "");
  if (voice.stage || starting) return;
  starting = true;
  set("problem", "");
  try {
    if (await invoke<boolean>("voice_ready")) await listen(begin, post, free); else if (WEB) set("problem", "Tephra on the PC does not have voice yet. Press its mic button once to get it."); else set("stage", "offer");
  } catch (e: any) {
    set("problem", e?.name === "NotFoundError" ? "No microphone was found." : e?.name === "NotAllowedError" ? WEB ? "The browser is not letting Tephra use the microphone." : "Windows is not letting Tephra use the microphone." : e?.name === "NotReadableError" ? "The microphone could not be started." : sentence(e?.message ?? e));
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
