// Talking instead of typing: records the microphone and turns it into text on this PC.
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { Channel, invoke, WEB } from "./bridge";
import { createStore } from "solid-js/store";
import { above, barge, begun, broken, chatter, halts, hearing, lone, opener, unfinished } from "./hearing";
import { withoutCall } from "./call";
import { watch } from "./lessons";
import { joined, type Mic, openMic, PIECE, RATE } from "./mic";
import { rateTracker } from "./rate";
import { halted, withoutEcho } from "./echo";
import { namesIn, withNames } from "./names";
import { notify } from "./notify";
import { hush, spoken, talking, userTalks } from "./speak";
import { current, hearsNow, sentence } from "./store";

export type VoiceKind = "full" | "q5" | "nano";
export const VOICE_MODELS = [
  { value: "q5", label: "Q5, 1.66 GB (recommended)" },
  { value: "nano", label: "Nano, 528 MB" },
  { value: "full", label: "Q8, 2.35 GB" },
  { value: "custom", label: "Custom file (.gguf / .bin)…" },
];
export const VOICE_SIZES: Record<string, number> = {
  full: 2_352_361_856,
  q5: 1_660_023_168,
  nano: 527_797_280,
};
export const VOICE_NAMES: Record<string, string> = {
  full: "Cohere Transcribe 2 (Q8, 2.35 GB)",
  q5: "Cohere Transcribe 2 (Q5, 1.66 GB)",
  nano: "Cohere Transcribe 2 Nano (528 MB)",
};
export const VOICE_SHORT: Record<string, string> = {
  full: "Transcribe 2 (Q8)",
  q5: "Transcribe 2 (Q5)",
  nano: "Nano",
};
export const fmtVoiceSize = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(2)} GB` : `${Math.round(n / 1e6)} MB`);

export type Stage = "" | "offer" | "download" | "listening" | "writing";
export type VoiceInfo = {
  active: VoiceKind | "custom";
  custom_path: string;
  custom_label: string;
  installed: string[];
  ready: boolean;
  offer_name: string;
  offer_size: number;
};
export const [voice, set] = createStore({
  stage: "" as Stage, free: false, done: 0, total: 0, rate: 0, seconds: 0, level: 0, wave: [] as number[], problem: "",
  /** What was heard so far and is not sent yet. */
  heard: "",
  pick: "q5" as VoiceKind,
  downloading: "" as VoiceKind | "",
  info: null as VoiceInfo | null,
});
export const setVoicePick = (k: VoiceKind) => set("pick", k);
hearsNow(() => voice.stage === "listening" && voice.free);
export const speaking = () => voice.stage === "listening" || voice.stage === "writing";

/** Whether a "No" can be an answer or an objection: something is being done, or was asked. */
const asks = () => /\?["'”’)*\s]*$/.test(String(current()?.items.findLast((i) => i.type === "agentMessage")?.text ?? ""));
const open = () => !!current()?.turn || asks();
/** Hands-free sends after this long without a voice, and waits longer when the words stop in the middle of a sentence. A lone "Now", which
 *  is often taken for "No", waits longest, and so does a word that broke off: the rest of the sentence is still to come. "Stop" goes first
 *  while something is being done. */
const wait = (words: string, voices?: number) => ((opener(words) && !open() ? 6 : broken(words, voices) ? (open() ? 3 : 6) : begun(words) ? 4 : unfinished(words) || (lone(words) && !asks()) ? 3 : halts(words) && current()?.turn ? 0.5 : 1) * RATE) / PIECE;
/** How much was said. A new reading may change a word or a comma without anything new being said. */
const size = (words: string) => words.replace(/[^\p{L}\p{N}]+/gu, "").length;
/** Past this length the start of a recording is settled, so that each new reading stays quick. */
const LONG = 20 * RATE;
/** How many moments of sound the wave shows. */
const WAVE = 32;
/** Started by its name, hands-free ends after this many seconds in which nobody spoke, nothing was being done and no task was shown. */
const CALM = 60;
/** What was heard when Tephra was called: the open microphone, and the sound since shortly before. `others` are the programs that use a
 *  microphone as well, which mostly means a call. */
export type Head = { mic: Mic; parts: Float32Array[]; voiced: ReturnType<typeof hearing>; others: () => Promise<string[]> };
/** Shows the words so far, replacing the ones it showed before. */
type Write = (words: string) => void;

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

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

/** Tells the model's hands to rest while words are being heard. It has to be said again before 2.5 seconds are over. */
let heeded = 0;
const heed = (on = true) => {
  if (on ? Date.now() - heeded < 700 : !heeded) return;
  heeded = on ? Date.now() : 0;
  invoke("computer_hears", { on }).catch(() => {});
};

/** Names on the screen and in the chat, which the speech model may write as it hears them. */
let names: string[] = ["Tephra", "Basalt"];
async function learnNames() {
  const titles = WEB ? [] : await invoke<string[]>("window_names").catch(() => []);
  const said = (current()?.items ?? []).filter((i) => i.type === "agentMessage").slice(-12).map((i) => String(i.text ?? "")).join("\n");
  // Of a title only what cannot be an ordinary word: STONKS, ChartBook.
  const marks = titles.flatMap((t) => [...(t.match(/\b\p{Lu}{4,}\b/gu) ?? []), ...namesIn(t).filter((n) => /\p{Ll}\p{Lu}/u.test(n))]);
  names = [...new Set(["Tephra", "Basalt", ...marks, ...namesIn(said)])].slice(0, 400);
}

let end: ((write: boolean) => void) | null = null;
let hurry = false;

/** Orders that end the voice at once. Anything else the user says stills it too, and it does not go on once that was sent. */
const QUIET = /^\W*(?:(?:no|please|ok|okay|tephra)[\s,.]+)*(?:stop|quiet|silence|enough|hush|shush|shut up|be quiet|stop talking)(?:[\s,.]+(?:it|that|now|please|stop|talking))*[\s.,!]*$/i;

async function listen(begin: () => Write, post: () => void, free: boolean, head?: Head) {
  const voiced = head?.voiced ?? hearing(), louder = above(), over_ = barge();
  /** When the voice was stilled because somebody talks over it, before any word is known. */
  let stilled = 0;
  let parts: Float32Array[] = head?.parts ?? [], count = 0, more = () => {}, began = head ? Date.now() : 0;
  const hear = (sound: Float32Array) => {
    parts.push(sound);
    if (voiced.take(sound))
      // Rises at once and falls slowly, so the ripples follow the voice without flickering.
      set({ level: Math.max(voiced.level, voice.level * 0.85), wave: [...voice.wave, voiced.level].slice(-WAVE) });
    if (voiced.spoken) began ||= Date.now();
    // Until somebody speaks, hands-free keeps only the last half second, so the first word is whole.
    if (free && !voiced.spoken) parts = parts.slice(-8);
    const own = free && talking(), long = louder(sound, own);
    if (over_(sound, own)) { stilled = Date.now(); userTalks(true); setTimeout(goesOn, 1600); }
    if (long) loud = parts.slice(-long);
    if (++count % 5 === 0 || long) more();
  };
  /** It was a cough or a knock if there are still no words: then the voice goes on. */
  const goesOn = () => {
    if (!stilled || (shown && !chatter(shown))) return;
    if (voiced.silent < 8 && Date.now() - stilled < 5000) return void setTimeout(goesOn, 300);
    stilled = 0;
    userTalks(false);
  };
  const mic = head?.mic ?? await openMic(hear);
  mic.hear = hear;

  learnNames();
  let write: Write | null = null, settled = "", shown = "", on = true, keep = false, whole = false, most = 0, grew = 0, calm = 0, call = !!head, halt = "", after = 0, loud: Float32Array[] | null = null;
  const text = (sound: Float32Array) => (sound.length < RATE / 3 ? Promise.resolve("") : invoke<string>("voice_text", sound.slice().buffer, { headers: { language: navigator.language.split("-")[0] } }));
  const mine = () => spoken(began || Date.now());
  const read = async () => {
    write ??= begin();
    // Over Tephra's own voice the model leaves out a single "Stop.", as it writes only one of two voices. Alone, that moment gives it away.
    const moment = loud;
    loud = null;
    if (moment && !halt && !shown) {
      halt = halted(await text(joined(moment)), mine());
      if (halt) { after = voiced.voices; settled = ""; parts.splice(0, parts.indexOf(moment.at(-1)!) + 1); write((shown = halt)); set("heard", halt); if (QUIET.test(halt)) hush(); userTalks(true); heed(); return; }
    }
    const count = parts.length;
    let sound = joined(parts);
    if (sound.length > LONG) {
      const cut = quietest(sound);
      settled = [settled, await text(sound.subarray(0, cut))].filter(Boolean).join(" ");
      sound = sound.slice(cut);
      parts.splice(0, count, sound);
    }
    // Tephra needs a moment to fall silent, and the model finds words even in silence, so the rest is read only once there is a voice in it.
    if (halt && voiced.voices - after < 8) return;
    const all = withNames([halt, withoutEcho([settled, await text(sound)].filter(Boolean).join(" "), mine(), talking())].filter(Boolean).join(" "), names), words = call ? withoutCall(all) : all;
    if (words !== shown) { write((shown = words)); set("heard", words); }
    if (free && on && shown && !chatter(shown)) { stilled = 0; userTalks(true); heed(); } else if (free && !halt && !stilled) userTalks(false);
  };

  hurry = false;
  set({ stage: "listening", free, seconds: 0, level: 0, wave: Array(WAVE).fill(0) });
  const clock = setInterval(() => {
    set("seconds", voice.seconds + 1);
    calm = current()?.turn || talking() || watch()?.state === "watching" || voiced.silent < RATE / PIECE ? 0 : calm + 1;
    if (head && calm >= CALM) finish();
  }, 1000);
  const ended = new Promise<void>((done) => { end = (write) => { on = false; keep = write; done(); }; });
  // A microphone that is unplugged ends the recording, and what was said stays.
  mic.gone = () => finish();
  /** Started by the name, a call in another program ends it, and what was heard is thrown away: it may have been said to somebody else. */
  const inCall = async () => {
    const by = on && head ? await head.others() : [];
    if (!on || !by.length) return false;
    finish(false);
    const why = `Hands-free has ended, as ${by[0]} is using the microphone. What was heard last was not sent.`;
    set("problem", why);
    notify(current()?.id ?? "", "Hands-free has ended", why).catch(() => {});
    return true;
  };
  const look = head && setInterval(inCall, 2000);
  /** How many pieces held a voice since the last message. Right after a call the name is among them, and the count says nothing. */
  let before = voiced.voices;
  const held = () => (call ? undefined : voiced.voices - before);
  const over = () => hurry || voiced.silent >= wait(shown, held());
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
        const stuck = !!shown && from - grew >= wait(shown, held()) + RATE / PIECE;
        // It is looked at once more before anything goes out, as a call may have begun a moment ago.
        if (on && (stuck || (over() && (whole || asked || failed))) && !(await inCall()) && on) {
          learnNames();
          if (failed) set("problem", failed); else if (shown && !asked && chatter(shown)) (write as Write | null)?.(""); else if (shown) { hush(); post(); }
          parts = parts.slice(-8); settled = shown = ""; set("heard", ""); most = 0; grew = count; write = null; whole = voiced.spoken = hurry = call = false; halt = ""; before = voiced.voices; began = 0; stilled = 0; userTalks(false);
        }
      } else if (hurry) { hurry = false; post(); }
      if (on) await Promise.race([new Promise<void>((r) => { more = r; }), ended]);
    }
  })();
  await ended;
  userTalks(false);
  hush();
  end = null;
  clearInterval(clock);
  clearInterval(look);
  mic.close();
  set({ stage: "writing", level: 0 });
  try {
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
  } finally {
    set({ stage: "", heard: "" });
    if (!keep) heed(false);
    if (!WEB) invoke("voice_release").catch(() => {});
  }
}

/** Hands-free: sends what was said so far without waiting for the pause. */
export const sendSpoken = () => { hurry = true; };

/** Ends a recording; its words stay unless it is thrown away. */
export const finish = (write = true) => end?.(write);

export async function refreshVoice(): Promise<VoiceInfo | null> {
  if (WEB) return null;
  const info = await invoke<VoiceInfo>("voice_info").catch(() => null);
  if (info) {
    set("info", info);
    if (info.active !== "custom") set("pick", info.active);
  }
  return info;
}

export async function chooseVoice(kind: string, path?: string): Promise<VoiceInfo> {
  set("problem", "");
  const info = await invoke<VoiceInfo>("voice_choose", { kind, path: path ?? null });
  set("info", info);
  if (info.active !== "custom") set("pick", info.active);
  return info;
}

export async function pickCustomVoice(): Promise<boolean> {
  set("problem", "");
  const picked = await pickFile({ multiple: false, filters: [{ name: "Speech model", extensions: ["gguf", "bin"] }] }).catch(() => null);
  if (!picked || typeof picked !== "string") return false;
  try {
    await chooseVoice("custom", picked);
    set("stage", "");
    return true;
  } catch (e) {
    set("problem", sentence(e));
    throw e;
  }
}

export async function removeVoice(kind: string): Promise<VoiceInfo> {
  set("problem", "");
  const info = await invoke<VoiceInfo>("voice_remove", { kind });
  set("info", info);
  return info;
}

let starting = false;
/** The mic button: starts listening, or stops. Words appear while you speak. Hands-free, the mic stays open and sends whenever you pause. */
export async function talk(begin: () => Write, post: () => void, free = false, head?: Head) {
  if (voice.stage === "listening") return finish();
  if (voice.stage === "offer") return void set("stage", "");
  if (voice.stage || starting) return;
  starting = true;
  set("problem", "");
  try {
    if (WEB) {
      if (await invoke<boolean>("voice_ready")) await listen(begin, post, free);
      else set("problem", "Tephra on the PC does not have voice yet. Press its mic button once to get it.");
    } else {
      const info = await refreshVoice();
      if (info?.ready) await listen(begin, post, free, head);
      else if (info?.active === "custom") set("problem", "Your custom voice model file is missing. Pick another in Settings > Voice.");
      else set("stage", "offer");
    }
  } catch (e: any) {
    set("problem", e?.name === "NotFoundError" ? "No microphone was found." : e?.name === "NotAllowedError" ? WEB ? "The browser is not letting Tephra use the microphone." : "Windows is not letting Tephra use the microphone." : e?.name === "NotReadableError" ? "The microphone could not be started." : sentence(e?.message ?? e));
  }
  starting = false;
}

export async function getVoice(kind?: string) {
  const target = (kind ?? voice.pick ?? "q5") as VoiceKind;
  set({ stage: "download", downloading: target, done: 0, total: 0, rate: 0, problem: "" });
  const progress = new Channel<[number, number]>();
  const track = rateTracker();
  progress.onmessage = ([done, total]) => set({ done, total, rate: track(done) });
  try {
    const info = await invoke<VoiceInfo>("voice_download", { kind: target, progress });
    set("info", info);
  } catch (e) {
    set("problem", sentence(e));
  }
  set({ stage: "", downloading: "", rate: 0 });
}
export const quiet = () => set("problem", "");
