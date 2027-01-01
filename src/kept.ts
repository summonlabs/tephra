// The copies there are of files from before the model changed them, as keep.rs lists them.
import { createSignal } from "solid-js";
import { invoke } from "./bridge";
import type { Kept, Report } from "./undo";

const [kept, setKept] = createSignal<{ on: boolean; size: number; turns: Kept[] }>({ on: true, size: 0, turns: [] });
export { kept };
export const refreshKept = () => invoke<{ on: boolean; size: number; turns: Kept[] }>("undo_list").then(setKept).catch((e) => console.warn(e));

/** Puts back how the files were before these turns of Codex, as one piece of work. A long job hands over all of its turns. */
export const undoTurns = async (turns: string[], anyway = false): Promise<Report> => {
  try { return await invoke<Report>("undo_run", { turns, anyway }); } finally { await refreshKept(); }
};
