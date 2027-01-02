// Reads the model's answers aloud, with a voice of Tephra's own (talk.rs) or one that Windows already has. It stops the moment the user says
// something.
import { Channel } from "@tauri-apps/api/core";
import { createSignal } from "solid-js";
import { invoke, WEB } from "./bridge";
import { aloud } from "./echo";
import { settings } from "./settings";
import { stretcher } from "./stretch";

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
/** The model writes faster than anybody talks: in twelve minutes of work the voice was up to 64 seconds behind. While answers wait, it goes a
 *  little faster. Seconds of sound that are handed over ahead, so that the pace can still change. */
const QUICK = 1.25, AHEAD = 1;
const pace = () => (queue.some((t) => !t.done) ? QUICK : 1);
let calm: Promise<void> = Promise.resolve(), player: AudioContext | null = null, loud: GainNode | null = null;
/** What is being read now. `read` is how far it has come. */
type Voice = { stop(): void; pause(): void; goOn(): void; read(): string };
/** The words up to this letter, and one word more, as it may have begun already: its rest would be taken for the start of what the user says. */
const upTo = (words: string, n: number) => words.slice(0, n).concat(words.slice(n).match(/^\S*(?:\s+\S+)?/)![0]);
/** Plays pieces of sound one after the other as they come. */
function play(words: string, voice: string, over: (read: string, wrong?: string) => void): Voice {
  const ctx = (player ??= new AudioContext({ sampleRate: RATE })), gain = (loud ??= (() => { const g = ctx.createGain(), top = ctx.createDynamicsCompressor(); top.threshold.value = -4; top.ratio.value = 20; top.attack.value = 0.002; g.connect(top); top.connect(ctx.destination); return g; })()); // Louder than it was made, its peaks are held down instead of crackling.
  gain.gain.value = settings.speak.volume / 100;
  ctx.resume();
  let from = 0, until = 0, made = false, gone = false, left = 0, quick = false;
  const nodes = new Set<AudioBufferSourceNode>();
  const end = (whole: boolean, wrong?: string) => {
    if (gone) return;
    gone = true;
    for (const n of nodes) { n.onended = null; try { n.stop(); } catch {} }
    if (!whole) calm = invoke("talk_hush").then(() => {}, () => {});
    over(whole ? words : voice_.read(), wrong);
  };
  const channel = new Channel<ArrayBuffer>(), waits: Float32Array[] = [], pull = stretcher();
  const put = (to: Float32Array) => {
    if (!to.length) return;
    const b = ctx.createBuffer(1, to.length, RATE), n = ctx.createBufferSource();
    b.getChannelData(0).set(to);
    n.buffer = b; n.connect(gain);
    const at = Math.max(ctx.currentTime + 0.03, until);
    from ||= at; until = at + b.duration; left++; nodes.add(n);
    n.onended = () => { nodes.delete(n); left--; feed(); };
    n.start(at);
  };
  /** Hands over what is due. The end of each piece asks for the next. */
  const feed = () => {
    while (!gone && waits.length && until - ctx.currentTime < AHEAD) { const by = pace(); quick ||= by > 1; put(pull.take(waits.shift()!, by)); }
    if (gone || waits.length || !made) return;
    put(pull.rest());
    if (!left) end(true);
  };
  channel.onmessage = (piece) => {
    const s = new Int16Array(piece);
    if (gone || !s.length) return;
    waits.push(Float32Array.from(s, (x) => x / 32768));
    feed();
  };
  // Not before the last one was told to stop, or that order would end this one.
  calm.then(() => (gone ? undefined : invoke("talk_say", { words, voice, sound: channel }))).then(() => { made = true; feed(); }).catch((e) => { console.warn(e); end(false, String(e)); });
  // It tells no words, so the place is taken from the time. These voices say about 14 letters in a second, and never 18, or 23 while they catch up.
  const voice_: Voice = { stop: () => end(false), pause: () => void ctx.suspend(), goOn: () => void ctx.resume(), read: () => upTo(words, Math.round((from ? Math.max(0, Math.min(until, ctx.currentTime) - from) : 0) * (quick ? 23 : 18))) };
  return voice_;
}
/** The volume takes effect while it talks. */
export const setVolume = (v: number) => { if (loud) loud.gain.value = v / 100; };

/** What was read, and when it ended, which is never while it is being read. */
type Mark = { words: string; until: number };
type Turn = { words: string; voice?: string; done?: (wrong?: string) => void };
let sampled = false, said: Mark[] = [], queue: Turn[] = [], playing: Voice | null = null, mark: Mark | null = null, whole = "", held: SpeechSynthesisUtterance | null = null, heard = false;
export const talking = () => said.some((s) => s.until === Infinity);
/** What a microphone that has been hearing a voice since then may have got from Tephra. The sound arrives there a little late. */
export const spoken = (since: number) => said.filter((s) => s.until + 500 > since).map((s) => s.words).join(" ");

/** Falls silent, and forgets what it was going to say. */
export function hush() { const all = queue; queue = []; playing?.stop(); for (const t of all) t.done?.(); }
/** Ends what was asked for in the settings to hear a voice. The answers stay. */
export function endSample() { const all = queue.filter((t) => t.done); queue = queue.filter((t) => !t.done); if (sampled) playing?.stop(); for (const t of all) t.done?.(); }
/** Whether the user is saying something. It waits for that and then goes on where it was. Who has Talk back on wants to hear all of it: on
 *  2027-01-01 it fell silent at every sound and threw away what came meanwhile, and was hardly heard at all. */
export function userTalks(on: boolean) {
  if (heard === on) return;
  heard = on;
  if (!playing || !mark) return void (on || next());
  if (on) { playing.pause(); mark.words = playing.read(); mark.until = Date.now(); } else { mark.words = whole; mark.until = Infinity; playing.goOn(); }
}

/** Reads this aloud after all that is waiting already, in the voice that is used or in another one. `done` is told when it is over, and what went wrong. */
export function say(text: string, voice?: string, done?: (wrong?: string) => void) {
  const words = aloud(text);
  if (!words) return done?.();
  // Who presses a voice waits for it, so that comes before the answers.
  if (done) queue.unshift({ words, voice, done }); else queue.push({ words, voice });
  next();
}
function next() {
  if (playing || heard) return;
  const turn = queue.shift();
  if (!turn) return;
  const { words, done } = turn, me: Mark = { words, until: Infinity }, want = turn.voice ?? settings.speak.voice, own = ownVoice(want);
  const over = (read: string, wrong?: string) => { if (mark !== me) return; if (me.until === Infinity) me.until = Date.now(); me.words = read; playing = mark = held = null; done?.(wrong); next(); };
  const begin = () => { said = [...said.filter((s) => s.until > Date.now() - 600_000), me]; mark = me; whole = words; sampled = !!done; };
  if (own) { begin(); playing = play(words, own, over); return; }
  const tongue = navigator.language.split("-")[0], mine = voices();
  const voice = mine.find((v) => v.name === want) ?? mine.find((v) => v.lang.startsWith(tongue)) ?? mine[0];
  if (!synth || (!voice && synth.getVoices().length)) { done?.(); return next(); }
  const u = new SpeechSynthesisUtterance(words);
  u.voice = voice ?? null;
  u.rate = (settings.speak.rate / 100) * pace();
  u.volume = Math.min(1, settings.speak.volume / 100);
  // How far it is: to the word the voice has told of, or to where it can be by now.
  let at = 0, ran = 0, since = Date.now();
  const read = () => upTo(words, at || Math.round((ran + (since ? Date.now() - since : 0)) * 0.025 * u.rate));
  u.onboundary = (e) => { at = e.charIndex; };
  // The browser may drop an utterance that nobody holds, and then never says that it is over.
  held = u;
  u.onend = () => over(words);
  u.onerror = () => over(read());
  begin();
  playing = { read, stop: () => { const r = read(); synth.cancel(); synth.resume(); over(r); }, pause: () => { ran += Date.now() - since; since = 0; synth.pause(); }, goOn: () => { since = Date.now(); synth.resume(); } };
  synth.speak(u);
}
