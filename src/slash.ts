// Commands typed into the message box, such as /compact. Tephra does them itself, so they never reach the model.
import { WEB } from "./bridge";
import { computer, switchComputer } from "./computer";
import { setPanel, setWhole } from "./panel";
import { startWatching } from "./lessons";
import { change, settings } from "./settings";
import { canSee, choose, compactNow, current, currentModel, exportSession, fork, newSession, rename, state } from "./store";

export const MODES = [
  { value: "ask", label: "Ask first", hint: "Works in the folder, asks before going further" },
  { value: "auto", label: "Auto", hint: "Works in the folder without asking" },
  { value: "full", label: "Full", hint: "Any file, any command, internet, never asks" },
];
type Choice = { value: string; hint: string };
type Command = {
  name: string;
  hint: () => string;
  /** The words it takes, or what is typed freely after it. */
  choices?: () => Choice[];
  takes?: string;
  /** It is about the open chat. */
  chat?: boolean;
  /** Only the PC itself can do it. */
  pc?: boolean;
  /** What to tell the user, if anything. An error is told too. */
  run: (word: string) => string | void | Promise<string | void>;
};

const working = () => !!(current()?.turn || current()?.checking);
const COMMANDS: Command[] = [
  { name: "compact", chat: true, hint: () => (working() ? "Sum up this chat when the current work is finished" : "Sum up this chat now to make room"), run: () => {
    if (!current()!.items.length) throw "There is nothing to compact yet.";
    const later = working();
    compactNow();
    return later ? "This chat is compacted when the current work is finished." : undefined;
  } },
  { name: "new", hint: () => "Start a new chat", run: () => void newSession() },
  { name: "pc", hint: () => `Use this PC: turn ${settings.computer ? "off" : "on"}`, run: async () => {
    if (!settings.computer && !canSee()) throw "The loaded model cannot see images.";
    const was = settings.computer;
    await switchComputer();
    if (settings.computer !== was && !computer.problem) return settings.computer ? "The model can use this PC." : "The model can no longer use this PC.";
  } },
  { name: "watch", pc: true, hint: () => "Show Tephra a task: it watches until you say done", run: async () => { await startWatching(); } },
  { name: "numbers", pc: true, hint: () => `On-screen numbers: turn ${settings.readout.on ? "off" : "on"}`, run: () => { change("readout", "on", !settings.readout.on); } },
  { name: "effort", hint: () => `How hard the model thinks: ${state.effort || "its own choice"}`, choices: () => (currentModel()?.reasoning?.supported_efforts ?? []).map((x: string) => ({ value: x, hint: x === state.effort ? "In use" : "" })), run: (word) => {
    choose("effort", word);
    return `Thinking: ${word}`;
  } },
  { name: "mode", hint: () => `What needs your yes: ${MODES.find((m) => m.value === state.mode)?.label}`, choices: () => MODES.map((m) => ({ value: m.value, hint: m.hint })), run: (word) => {
    choose("mode", word as any);
    return `Permissions: ${MODES.find((m) => m.value === word)!.label}`;
  } },
  { name: "fork", chat: true, hint: () => "Carry on in a copy of this chat", run: () => {
    if (working()) throw "Wait until the current work is finished, or stop it.";
    fork(current()!.id);
  } },
  { name: "rename", chat: true, takes: "a name", hint: () => "Give this chat another name", run: (word) => { rename(current()!.id, word); } },
  { name: "context", hint: () => "See what fills the context", run: () => { setWhole(false); setPanel("context"); } },
  { name: "export", chat: true, hint: () => "Save this chat to a file", run: () => { exportSession(current()!.id); } },
];

const here = (c: Command) => !(c.pc && WEB) && !(c.choices && !c.choices().length);
const parse = (text: string) => {
  const m = text.match(/^\/([a-z]+)(?:[ \t]+([^\n]*))?\s*$/i), command = m && COMMANDS.find((c) => c.name === m[1].toLowerCase() && here(c));
  // Anything after a command that takes nothing makes it an ordinary message, as does a path.
  return command && (command.choices || command.takes || !m[2]?.trim()) ? { command, word: (m[2] ?? "").trim() } : null;
};

export type Offer = { title: string; hint: string; text: string; done: boolean };
/** What fits what is typed so far. `text` goes into the box, and `done` means that it can be carried out as it is. */
export function offers(text: string): Offer[] {
  const name = text.match(/^\/([a-z]*)$/i)?.[1].toLowerCase();
  if (name !== undefined) {
    const fit = COMMANDS.filter((c) => here(c) && (!c.chat || current()) && c.name.startsWith(name));
    return fit.map((c) => ({ title: `/${c.name}`, hint: c.hint(), text: `/${c.name}${c.choices || c.takes ? " " : ""}`, done: !c.choices && !c.takes }));
  }
  const p = text.includes("\n") ? null : parse(text);
  return (p?.command.choices?.() ?? []).filter((c) => c.value.toLowerCase().startsWith(p!.word.toLowerCase())).map((c) => ({ title: c.value, hint: c.hint, text: `/${p!.command.name} ${c.value}`, done: true }));
}

/** Carries out a command. False means that the text is not one and is a message for the model. */
export function carryOut(text: string, tell: (words: string) => void): boolean {
  const p = parse(text);
  if (!p) return false;
  const { command, word } = p;
  const run = async () => {
    if (command.chat && !current()) throw "Open a chat first.";
    if (command.takes && !word) throw `Type ${command.takes} after /${command.name}.`;
    const choice = command.choices?.().find((c) => c.value.toLowerCase() === word.toLowerCase());
    if (command.choices && !choice) throw `/${command.name} takes ${command.choices().map((c) => c.value).join(", ")}.`;
    return command.run(choice?.value ?? word);
  };
  run().then((said) => { if (said) tell(said); }, (e) => tell(String(e?.message ?? e)));
  return true;
}
