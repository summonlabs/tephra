// The folders chats work in, when one gets another name or is gone. The logs of the chats are never changed: what Codex
// wrote there stays, and Tephra keeps beside it, for each chat, where its folder is now. It is kept by chat and not by path,
// as a new folder may take the old name.
import { batch } from "solid-js";
import { far, invoke } from "./bridge";
import { change, settings } from "./settings";
import { drain, isChat, keyOf, noteMove, set, state } from "./store";

const plain = (path: string) => path.replace(/^\\\\\?\\/, "").replace(/[\\/]+$/, "");
const nameOf = (path: string) => plain(path).split(/[\\/]/).at(-1) ?? "";
/** The chat's folder, if it is not the one Codex knows. */
export const where = (id: string) => (settings.moved[id] ? { cwd: settings.moved[id] } : {});

/** What a chat says about its folder: the names if only those changed, or else where it is now. */
export function moveWords(from: string, to: string): string {
  const above = (p: string) => keyOf(p.slice(0, p.length - nameOf(p).length));
  return above(from) === above(to) ? `Folder renamed: ${nameOf(from)} → ${nameOf(to)}` : `Folder is now ${to}`;
}

/** Whether a folder is there, and where it went if not. Its number in Windows is noted as long as it is there. */
async function look(path: string): Promise<{ there: boolean; now: string | null }> {
  const key = keyOf(path);
  try {
    const r = await invoke<{ there: boolean; id: string | null; now: string | null }>("folder_look", { path: plain(path), id: settings.ids[key] ?? null });
    if (r.there && r.id && r.id !== settings.ids[key]) change("ids", key, r.id);
    return r;
  } catch {
    return { there: true, now: null }; // not knowing is no reason to stop anybody
  }
}
export const isThere = async (path: string) => (await look(path)).there;

/** Looks for the folder of a chat. False if it is gone, which the message box then says. */
export async function lookAt(id: string): Promise<boolean> {
  const cwd = state.sessions[id]?.cwd;
  if (!cwd || !state.chats || isChat(cwd)) return true;
  const r = await look(cwd), found = r.there ? null : { now: r.now };
  batch(() => {
    for (const s of Object.values(state.sessions)) if (keyOf(s.cwd) === keyOf(cwd) && (found || s.missing)) set("sessions", s.id, "missing", found);
  });
  return r.there;
}

/** Notes the number of every folder in the list, so that one is found again after it got another name. */
export async function remember() {
  const paths = new Map(Object.values(state.sessions).filter((s) => state.chats && !isChat(s.cwd)).map((s) => [keyOf(s.cwd), s.cwd]));
  for (const path of paths.values()) await look(path);
}

/** From now on these chats work in another folder. */
function point(ids: string[], from: string, to: string) {
  const old = plain(from);
  batch(() => {
    for (const id of ids) {
      const was = plain(state.sessions[id].cwd), cwd = plain(to) + was.slice(old.length);
      if (cwd !== was) noteMove(id, was, cwd);
      set("sessions", id, { cwd, missing: null });
      change("moved", id, cwd);
    }
    // The folder keeps its place in the list, unless the one it now is has a place already.
    const a = keyOf(from), b = keyOf(to);
    if (settings.folders.includes(a) && a !== b) change("folders", settings.folders.includes(b) ? settings.folders.filter((k: string) => k !== a) : settings.folders.map((k: string) => (k === a ? b : k)));
    if (keyOf(state.folder) === a) set("folder", plain(to));
  });
  look(to);
  for (const id of ids) drain(id);
}

/** Has the chats of a folder that is gone use the one it was renamed to, or one the user picked. */
export const useFolder = far("useFolder", async (id: string, path: string | null) => {
  const s = state.sessions[id], to = path?.trim() || s?.missing?.now;
  if (!s || !to) return;
  if (!/^([a-z]:[\\/]|\\\\)/i.test(to) || !(await isThere(to))) throw new Error("That folder is not on this PC.");
  if (isChat(to)) throw new Error("That folder belongs to a chat without a project.");
  const from = s.cwd;
  point(Object.values(state.sessions).filter((x) => keyOf(x.cwd) === keyOf(from)).map((x) => x.id), from, to);
});

/** Renames the real folder, and then the chats in it and below it follow. If Windows refuses, nothing changes. */
export const renameFolder = far("renameFolder", async (path: string, name: string) => {
  if (name.trim() === nameOf(path)) return;
  const key = keyOf(path), inside = () => Object.values(state.sessions).filter((s) => keyOf(s.cwd) === key || keyOf(s.cwd).startsWith(`${key}\\`));
  if (inside().some((s) => s.turn || s.checking)) throw new Error("Wait until the work in this folder is finished, or stop it.");
  const to = await invoke<string>("folder_rename", { path: plain(path), name });
  point(inside().map((s) => s.id), path, to);
});

/** Looks again when the user comes back to the window, as folders are renamed elsewhere. */
export const lookAgain = far("lookAgain", async () => { if (state.active) await lookAt(state.active); });
