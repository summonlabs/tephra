// The same interface runs in Tephra's window and, through the local address, in a browser or on a phone. There, what the
// user does is sent to the window and done by it, so both always have the same features.
import { Channel as OwnChannel, invoke as own } from "@tauri-apps/api/core";
import { type Answer, sealed } from "./sealed";

/** True in a browser, where there is no Tauri. */
export const WEB = !("__TAURI_INTERNALS__" in window);

// This device's key, which the user links once on the PC. Kept with getItem, as a storage has a property named "key" itself.
const NAME = "tephra-device";
let key = "";
if (WEB) {
  try { key = localStorage.getItem(NAME) || ""; } catch {}
  if (!/^[0-9a-f]{48}$/.test(key)) {
    key = Array.from(crypto.getRandomValues(new Uint8Array(24)), (b) => b.toString(16).padStart(2, "0")).join("");
    try { localStorage.setItem(NAME, key); } catch {} // a private window has to be linked again each time
  }
}
/** On the PC itself nothing leaves it, so nothing has to be sealed. */
const HERE = ["127.0.0.1", "localhost"].includes(location.hostname);
export const ask = (path: string, body?: unknown): Promise<Answer> => {
  const method = body === undefined ? "GET" : "POST", words = body === undefined ? undefined : JSON.stringify(body);
  return HERE ? fetch(path, { cache: "no-store", method, body: words, headers: { "X-Tephra": "1" } })
    : sealed(key, method, path, words === undefined ? undefined : new TextEncoder().encode(words));
};

/** Which chat the user of this device sees. An order counts for that one, even if the window has moved on. */
export const here = { chat: () => null as string | null, folder: () => "" };

/** Has the window do something, and returns what came of it. */
export async function rpc(name: string, args: unknown[]): Promise<any> {
  const r = await ask("/call", { name, args, chat: here.chat(), folder: here.folder() }).catch(() => null);
  if (!r?.ok) throw new Error("Tephra on the PC cannot be reached.");
  const { value, error } = await r.json();
  if (error) throw new Error(error);
  return value;
}

/** What the window does for other devices, by name. */
export const deeds: Record<string, (...args: any[]) => any> = {};
/** Marks something only the window can do. In a browser, calling it asks the window. */
export function far<F extends (...args: any[]) => any>(name: string, f: F): F {
  deeds[name] = f;
  return WEB ? (((...args: unknown[]) => rpc(name, args)) as F) : f;
}

/** Sends sound to be written down. */
async function voice(sound: ArrayBuffer, language: string): Promise<string> {
  const r = await (HERE ? fetch("/voice", { method: "POST", body: sound, headers: { "X-Tephra": "1", Language: language } })
    : sealed(key, "POST", "/voice", new Uint8Array(sound), language)).catch(() => null);
  if (!r?.ok) throw new Error("Tephra on the PC cannot be reached.");
  const { value, error } = await r.json();
  if (error) throw new Error(error);
  return value;
}
/** Browsers give the microphone only to a page whose connection is secure. */
export const MIC = !WEB || (isSecureContext && !!navigator.mediaDevices);

/** Commands of Tephra's own program that other devices may give. */
export const OPEN = new Set(["voice_ready", "computer_hears", "basalt_contexts", "set_basalt_context", "session_part", "session_context", "session_text", "all_sessions", "undo_list", "attach_new", "attach_open", "attach_part", "attach_drop"]);
export const invoke: typeof own = WEB
  ? (((cmd: string, args: unknown, more?: { headers: { language: string } }) => (cmd === "voice_text" ? voice(args as ArrayBuffer, more!.headers.language) : OPEN.has(cmd) ? rpc("invoke", [cmd, args]) : Promise.reject(new Error("That works only on the PC.")))) as typeof own)
  : own;
export const Channel = (WEB ? class { onmessage = () => {}; } : OwnChannel) as typeof OwnChannel;
