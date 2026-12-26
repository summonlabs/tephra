// Lets browsers and phones in through the local address, and does what they ask for.
import { Channel, deeds, invoke, OPEN, WEB } from "./bridge";
import { createStore } from "solid-js/store";
import { change, settings } from "./settings";
import { newSession, open, sentence, state, stop, submit } from "./store";
import { notify } from "./notify";
import { share } from "./sync";

export const [remote, setRemote] = createStore({ link: "", phone: "", error: "", asking: false, knocks: [] as Knock[] });

export type Device = { id: string; name: string; since: number };
type Knock = { id: string; name: string; number: string; until: number };
const last = new Map<string, number>(), refused = new Set<string>();
/** A device that is not linked yet asks again every moment while its page is open. Its number changes with every opening. */
function knock(k: Omit<Knock, "until"> & { left: number }) {
  if (refused.has(k.id + k.number)) return;
  clearTimeout(last.get(k.id));
  last.set(k.id, window.setTimeout(() => setRemote("knocks", (a) => a.filter((x) => x.id !== k.id)), 6000));
  const now = { id: k.id, name: k.name, number: k.number, until: Date.now() + k.left * 1000 }, at = remote.knocks.findIndex((x) => x.id === k.id);
  if (at >= 0) return void (remote.knocks[at].number !== k.number && setRemote("knocks", at, now));
  // No more than a few at a time, so that nobody can fill the window with them.
  if (remote.knocks.length >= 3) return;
  setRemote("knocks", (a) => [...a, now]);
  // The number is typed in the window, which may be in the tray or behind others.
  notify("", `${k.name} wants to link to Tephra`, "Click here and type the number it shows.");
}
export function admit(k: Knock, yes: boolean) {
  setRemote("knocks", (a) => a.filter((x) => x.id !== k.id));
  if (!yes) return void refused.add(k.id + k.number);
  change("devices", [...settings.devices.filter((d: Device) => d.id !== k.id), { id: k.id, name: k.name, since: Date.now() }]);
  return invoke("remote_devices", { devices: settings.devices.map((d: Device) => d.id) });
}
export function forget(id: string) {
  change("devices", settings.devices.filter((d: Device) => d.id !== id));
  return invoke("remote_devices", { devices: settings.devices.map((d: Device) => d.id) });
}

type Call = { do: "call"; id: number; name: string; args: any[]; chat: string | null; folder: string };
/** Orders of a script, which knows nothing of the rest. */
type Order = { do: "send"; chat?: string | null; text: string } | { do: "open"; chat: string } | { do: "new" } | { do: "stop"; chat?: string };

/** What works on the chat that is open here, which has to be the one the other device shows. */
const ON_CHAT = new Set(["submit", "stop", "enqueue", "compactNow", "findFiles", "undoEdit", "dropEdit"]);
async function goTo(chat: string | null, folder = "") {
  if (chat === state.active && (chat || folder === state.folder)) return;
  if (!chat) return newSession(folder);
  if (!state.sessions[chat]) throw "That chat is gone.";
  await open(chat);
}

async function carry(c: Call) {
  let answer: { value?: unknown; error?: string };
  try {
    if (state.phase !== "ready" && ["submit", "open", "fork", "edit", "removeFrom"].includes(c.name)) throw "Tephra is not connected to Basalt yet.";
    if (ON_CHAT.has(c.name)) await goTo(c.chat, c.folder);
    const deed = Object.hasOwn(deeds, c.name) ? deeds[c.name] : undefined;
    if (!deed || !Array.isArray(c.args)) throw "Tephra on the PC does not know how to do that.";
    answer = { value: await deed(...c.args) };
  } catch (e) {
    answer = { error: sentence(e) };
  }
  invoke("remote_reply", { id: c.id, body: JSON.stringify(answer) });
}

async function obey(o: Order) {
  try {
    if (state.phase !== "ready") throw "Tephra is not connected to Basalt yet.";
    if (o.do === "new") newSession();
    if (o.do === "open") await goTo(o.chat);
    if (o.do === "stop") { if (o.chat) await goTo(o.chat); stop(); }
    if (o.do === "send" && typeof o.text === "string" && o.text.trim()) {
      if (o.chat !== undefined) await goTo(o.chat);
      await submit(o.text.trim());
    }
  } catch (e) {
    console.warn("an order failed", sentence(e));
  }
}

deeds.invoke = (cmd: string, args: any) => {
  if (!OPEN.has(cmd)) throw "That works only on the PC.";
  return invoke(cmd, args);
};

let quit: (() => void) | undefined;
/** Opens the address if it was left on. */
export async function openRemote() {
  if (WEB || !settings.remote) return;
  const orders = new Channel<Order | Call | ({ do: "knock"; left: number } & Omit<Knock, "until">)>();
  orders.onmessage = (o) => void (o.do === "knock" ? knock(o) : o.do === "call" ? carry(o) : obey(o));
  try {
    const [link, phone] = await invoke<string[]>("remote_start", { phone: settings.phone, devices: settings.devices.map((d: Device) => d.id), orders });
    if (!settings.remote) return void invoke("remote_stop");
    setRemote({ link, phone, error: "" });
  } catch (e) {
    return setRemote({ link: "", phone: "", error: sentence(e) });
  }
  quit?.();
  quit = share();
}

export async function again() {
  quit?.();
  quit = undefined;
  setRemote({ link: "", phone: "", error: "" });
  if (settings.remote) await openRemote(); else await invoke("remote_stop");
}
export function switchRemote(on: boolean) {
  change("remote", on);
  return again();
}
export async function switchPhone(on: boolean) {
  change("phone", on);
  await again();
  if (!on || !remote.phone) return;
  setRemote("asking", true);
  const wrong = await invoke("remote_let_in").then(() => "", sentence);
  setRemote("asking", false);
  if (settings.phone) setRemote("error", wrong);
}
