// Reads the model's answers aloud with a voice that Windows already has. It stops the moment the user says something.
import { createSignal } from "solid-js";
import { aloud } from "./echo";
import { settings } from "./settings";

const synth: SpeechSynthesis | undefined = globalThis.speechSynthesis;
export const SPEAKS = !!synth;
/** The voices on this PC. Ones that send the text to a server are left out. */
const [voices, setVoices] = createSignal<SpeechSynthesisVoice[]>([]);
const load = () => setVoices((synth?.getVoices() ?? []).filter((v) => v.localService));
load();
synth?.addEventListener?.("voiceschanged", load);
export const voiceNames = () => voices().map((v) => v.name);

/** What was read, and when it ended, which is never while it is being read. */
let said: { words: string; until: number }[] = [], next = "", now: SpeechSynthesisUtterance | null = null, heard = false;
export const talking = () => said.some((s) => s.until === Infinity);
/** What a microphone that has been hearing a voice since then may have got from Tephra. The sound arrives there a little late. */
export const spoken = (since: number) => said.filter((s) => s.until + 500 > since).map((s) => s.words).join(" ");

export function hush() { next = ""; synth?.cancel(); }
/** Whether the user is saying something. Nothing is read then, and what comes in the meantime is not made up for. */
export function userTalks(on: boolean) { heard = on; if (on) hush(); }

export function say(text: string) {
  const words = aloud(text);
  if (!synth || !words || heard) return;
  // While one is being read, only the newest waits. Older ones have been overtaken by then.
  if (talking()) { next = words; return; }
  const tongue = navigator.language.split("-")[0], mine = voices();
  const voice = mine.find((v) => v.name === settings.speak.voice) ?? mine.find((v) => v.lang.startsWith(tongue)) ?? mine[0];
  if (!voice && synth.getVoices().length) return;
  const u = new SpeechSynthesisUtterance(words), mark = { words, until: Infinity };
  u.voice = voice ?? null;
  u.rate = settings.speak.rate / 100;
  // Cut off, it is remembered as far as it was read: to the word the voice has told of, or to where it can be by now. One word more, as it
  // may have begun already, and its rest would be taken for the start of what the user says.
  let at = 0;
  const began = Date.now(), upTo = (n: number) => words.slice(0, n).concat(words.slice(n).match(/^\S*(?:\s+\S+)?/)![0]);
  u.onboundary = (e) => { at = e.charIndex; };
  // The browser may drop an utterance that nobody holds, and then never says that it is over.
  now = u;
  u.onend = () => over(words);
  u.onerror = () => over(upTo(at || Math.round((Date.now() - began) * 0.025 * u.rate)));
  const over = (read: string) => { if (mark.until !== Infinity) return; mark.words = read; mark.until = Date.now(); if (now === u) now = null; const n = next; next = ""; if (n) say(n); };
  said = [...said.filter((s) => s.until > Date.now() - 600_000), mark];
  synth.speak(u);
}
