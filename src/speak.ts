// Reads the model's answers aloud, with a voice of Tephra's own (talk.rs) or one that Windows already has. It stops the moment the user says
// something.
import { Channel } from "@tauri-apps/api/core";
import { createSignal } from "solid-js";
import { invoke, WEB } from "./bridge";
import { aloud } from "./echo";
import { settings } from "./settings";

const synth: SpeechSynthesis | undefined = globalThis.speechSynthesis;
export const SPEAKS = !!synth || !WEB;
/** The voices on this PC. Ones that send the text to a server are left out. */
const [voices, setVoices] = createSignal<SpeechSynthesisVoice[]>([]);
const load = () => setVoices((synth?.getVoices() ?? []).filter((v) => v.localService));
load();
synth?.addEventListener?.("voiceschanged", load);
export const voiceNames = () => voices().map((v) => v.name);

/** Tephra's own voices. They are there once their model was fetched. */
export type Talker = { name: string; own: boolean };
/** `voices` are on this PC. `list` is what Tephra knows, with the name of the file if it is here. */
export type Talkers = { ready: boolean; voices: Talker[]; list?: { name: string; who: string; first: boolean; voice: string | null }[] };
export const [talkers, setTalkers] = createSignal<Talkers>({ ready: false, voices: [] });
/** How a voice of Tephra's own is written in the settings, beside the names of Windows. */
export const OWN = "tephra:";
export const refreshTalkers = () => (WEB ? Promise.resolve() : invoke<Talkers>("talk_info").then((i) => { setTalkers(i); }).catch((e) => console.warn(e)));
/** The voice of Tephra's own that is used now: the one picked, or the first one if nothing was picked. */
export const ownVoice = (want = settings.speak.voice): string | undefined => {
  const { ready, voices: all } = talkers();
  if (!ready || (want && !want.startsWith(OWN))) return;
  return (all.find((v) => OWN + v.name === want) ?? all[0])?.name;
};
/** Gets the model ready, so that the first answer does not wait for it. */
export const warm = () => { const v = settings.speak.on && ownVoice(); if (v) invoke("talk_warm", { voice: v }).catch((e) => console.warn(e)); };

const RATE = 24_000;
let player: AudioContext | null = null, loud: GainNode | null = null;
/** Plays pieces of sound one after the other as they come. */
function play(words: string, voice: string, over: (played: number, whole: boolean, wrong?: string) => void) {
  const ctx = (player ??= new AudioContext({ sampleRate: RATE })), gain = (loud ??= (() => { const g = ctx.createGain(), top = ctx.createDynamicsCompressor(); top.threshold.value = -4; top.ratio.value = 20; top.attack.value = 0.002; g.connect(top); top.connect(ctx.destination); return g; })()); // Louder than it was made, its peaks are held down instead of crackling.
  gain.gain.value = settings.speak.volume / 100;
  ctx.resume();
  let from = 0, until = 0, made = false, gone = false, left = 0;
  const nodes = new Set<AudioBufferSourceNode>();
  const end = (whole: boolean, wrong?: string) => {
    if (gone) return;
    gone = true;
    for (const n of nodes) { n.onended = null; try { n.stop(); } catch {} }
    if (!whole) invoke("talk_hush").catch(() => {});
    over(from ? Math.max(0, Math.min(until, ctx.currentTime) - from) : 0, whole, wrong);
  };
  const channel = new Channel<ArrayBuffer>();
  channel.onmessage = (piece) => {
    const s = new Int16Array(piece);
    if (gone || !s.length) return;
    const b = ctx.createBuffer(1, s.length, RATE), to = b.getChannelData(0), n = ctx.createBufferSource();
    for (let i = 0; i < s.length; i++) to[i] = s[i] / 32768;
    n.buffer = b; n.connect(gain);
    const at = Math.max(ctx.currentTime + 0.03, until);
    from ||= at; until = at + b.duration; left++; nodes.add(n);
    n.onended = () => { nodes.delete(n); if (!--left && made) end(true); };
    n.start(at);
  };
  invoke("talk_say", { words, voice, sound: channel }).then(() => { made = true; if (!left) end(true); }).catch((e) => { console.warn(e); end(false, String(e)); });
  return { stop: () => end(false) };
}
let playing: { stop(): void } | null = null;
/** Keeps still for a moment, and goes on where it was. */
export const hold = () => { if (playing) player?.suspend(); else synth?.pause(); };
export const goOn = () => { if (playing) player?.resume(); else synth?.resume(); };
/** The volume takes effect while it talks. */
export const setVolume = (v: number) => { if (loud) loud.gain.value = v / 100; };

/** What was read, and when it ended, which is never while it is being read. */
let said: { words: string; until: number }[] = [], next: { text: string; voice?: string; done?: (wrong?: string) => void } | null = null, now: SpeechSynthesisUtterance | null = null, heard = false;
export const talking = () => said.some((s) => s.until === Infinity);
/** What a microphone that has been hearing a voice since then may have got from Tephra. The sound arrives there a little late. */
export const spoken = (since: number) => said.filter((s) => s.until + 500 > since).map((s) => s.words).join(" ");

export function hush() { const n = next; next = null; n?.done?.(); playing?.stop(); synth?.cancel(); }
/** Whether the user is saying something. Nothing is read then, and what comes in the meantime is not made up for. */
export function userTalks(on: boolean) { heard = on; if (on) hush(); }

/** Reads this aloud, in the voice that is used or in another one. `done` is told when it is over, and what went wrong. */
export function say(text: string, other?: string, done?: (wrong?: string) => void) {
  const words = aloud(text), want = other ?? settings.speak.voice;
  if (!words || heard) return done?.();
  // While one is being read, only the newest waits. Older ones have been overtaken by then.
  if (talking()) { next?.done?.(); next = { text, voice: other, done }; return; }
  const upTo = (n: number) => words.slice(0, n).concat(words.slice(n).match(/^\S*(?:\s+\S+)?/)![0]), mark = { words, until: Infinity };
  const over = (read: string, wrong?: string) => { if (mark.until !== Infinity) return; mark.words = read; mark.until = Date.now(); playing = now = null; done?.(wrong); const n = next; next = null; if (n) say(n.text, n.voice, n.done); };
  const begin = () => { said = [...said.filter((s) => s.until > Date.now() - 600_000), mark]; };
  const own = ownVoice(want);
  if (own) {
    begin();
    // It tells no words, so the place is taken from the time. These voices say about 14 letters in a second, and never 18.
    playing = play(words, own, (played, whole, wrong) => over(whole ? words : upTo(Math.round(played * 18)), wrong));
    return;
  }
  if (!synth) return done?.();
  const tongue = navigator.language.split("-")[0], mine = voices();
  const voice = mine.find((v) => v.name === want) ?? mine.find((v) => v.lang.startsWith(tongue)) ?? mine[0];
  if (!voice && synth.getVoices().length) return done?.();
  const u = new SpeechSynthesisUtterance(words);
  u.voice = voice ?? null;
  u.rate = settings.speak.rate / 100;
  u.volume = Math.min(1, settings.speak.volume / 100);
  // Cut off, it is remembered as far as it was read: to the word the voice has told of, or to where it can be by now. One word more, as it
  // may have begun already, and its rest would be taken for the start of what the user says.
  let at = 0;
  const began = Date.now();
  u.onboundary = (e) => { at = e.charIndex; };
  // The browser may drop an utterance that nobody holds, and then never says that it is over.
  now = u;
  u.onend = () => over(words);
  u.onerror = () => over(upTo(at || Math.round((Date.now() - began) * 0.025 * u.rate)));
  begin();
  synth.speak(u);
}
