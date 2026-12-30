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

let said: { words: string; until: number }[] = [], next = "";
/** What the microphone may just have heard from Tephra. It lags a little behind. */
export const spoken = () => { said = said.filter((s) => s.until > Date.now()); return said.map((s) => s.words).join(" "); };

export function hush() { next = ""; synth?.cancel(); }

export function say(text: string) {
  const words = aloud(text);
  if (!synth || !words) return;
  // While one is being read, only the newest waits. Older ones have been overtaken by then.
  if (synth.speaking) { next = words; return; }
  const u = new SpeechSynthesisUtterance(words), mark = { words, until: Infinity }, tongue = navigator.language.split("-")[0];
  u.voice = voices().find((v) => v.name === settings.speak.voice) ?? voices().find((v) => v.lang.startsWith(tongue)) ?? null;
  u.rate = settings.speak.rate / 100;
  u.onend = u.onerror = () => { mark.until = Date.now() + 3000; const n = next; next = ""; if (n) say(n); };
  said.push(mark);
  synth.speak(u);
}
