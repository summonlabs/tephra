// Files in a message. The window reads them in pieces and the PC keeps a copy, which goes into the folder of the chat when the
// message is sent. The model is told where each one is in a few lines under the words. Codex keeps only those, so a message
// that is read again gets its files from there.
import { invoke, WEB } from "./bridge";

/** Without a path it still waits, under its number. */
export type Attached = { id: string; name: string; about: string; path?: string };
/** A file or a whole folder, as the user gave it. */
export type Given = { name: string; folder: boolean; size: number; files: { path: string; file: File }[] };

/** So many go with one message, and a folder holds so many. */
export const MOST = 20, IN_FOLDER = 5000;
/** A page sends all of it over the network. */
const LARGEST = WEB ? 500 * 2 ** 20 : 20 * 2 ** 30;
const PIECE = WEB ? 2 ** 20 : 8 * 2 ** 20;

const MARK = "Attached files. These are copies in the folder of this chat, so work on them, and say where one is if you change it:";
const LINE = /^- (.+) \(((?:folder, \d+ files?, )?[\d.]+ (?:bytes?|KB|MB|GB))(?:, named "(.*)")?\)$/;

export function fmtSize(n: number): string {
  if (n < 1024) return `${n} ${n === 1 ? "byte" : "bytes"}`;
  const at = Math.min(3, Math.floor(Math.log2(n) / 10)), x = n / 2 ** (10 * at);
  return `${x < 10 ? Math.round(x * 10) / 10 : Math.round(x)} ${["", "KB", "MB", "GB"][at]}`;
}
const last = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** What the model gets: the words, and under them where the files are. */
export const withFiles = (text: string, files: Attached[]) => files.length
  ? `${text ? `${text}\n\n` : ""}${MARK}\n${files.map((f) => `- ${f.path ?? f.name} (${f.about}${f.path && last(f.path) !== f.name ? `, named "${f.name}"` : ""})`).join("\n")}` : text;

/** The words of a message and its files, apart again. */
export function parted(text: string): { words: string; files: Attached[] } {
  const at = text.lastIndexOf(MARK), lines = at < 0 ? [] : text.slice(at + MARK.length).trim().split("\n").map((l) => l.match(LINE));
  if (!lines.length || !lines.every(Boolean) || (text.slice(0, at).trim() && !text.slice(0, at).endsWith("\n\n"))) return { words: text, files: [] };
  return { words: text.slice(0, at).replace(/\n+$/, ""), files: lines.map((m) => ({ id: "", name: m![3] ?? last(m![1]), about: m![2], path: m![1] })) };
}

/** What was dropped or pasted. It has to be asked at once, as the browser forgets it after the event. */
export function given(from: DataTransfer | null): Promise<Given[]> {
  const all = [...(from?.items ?? [])].filter((i) => i.kind === "file").map((i) => ({ entry: i.webkitGetAsEntry?.(), file: i.getAsFile() }));
  return Promise.all(all.map(async ({ entry, file }) => (entry?.isDirectory ? whole(entry as FileSystemDirectoryEntry) : file && single(file)))).then((list) => list.filter((x) => !!x));
}
export const single = (file: File): Given => ({ name: file.name || "file", folder: false, size: file.size, files: [{ path: "", file }] });
async function whole(top: FileSystemDirectoryEntry): Promise<Given> {
  const files: Given["files"] = [];
  const walk = async (dir: FileSystemDirectoryEntry, path: string) => {
    const reader = dir.createReader();
    // It tells a hundred at a time, and nothing once that was all.
    for (let some: FileSystemEntry[]; files.length <= IN_FOLDER && (some = await new Promise<FileSystemEntry[]>((done, fail) => reader.readEntries(done, fail))).length;)
      for (const e of some) {
        if (files.length > IN_FOLDER) return;
        if (e.isDirectory) await walk(e as FileSystemDirectoryEntry, `${path}${e.name}/`);
        else files.push({ path: path + e.name, file: await new Promise<File>((done, fail) => (e as FileSystemFileEntry).file(done, fail)) });
      }
  };
  // One that cannot be read is said when it is its turn.
  await walk(top, "").catch(() => files.push({ path: "", file: null! }));
  return { name: top.name, folder: true, size: files.reduce((n, f) => n + (f.file?.size ?? 0), 0), files };
}

const unread = (name: string, e?: any) => e?.name === "NotFoundError" ? `${name} is not there any more.`
  : `${name} could not be read. If it is open in another program, close it there and add it again.`;
const asText = (b: Blob) => new Promise<string>((done, fail) => {
  const r = new FileReader();
  r.onload = () => done((r.result as string).split(",")[1] ?? "");
  r.onerror = () => fail(r.error);
  r.readAsDataURL(b);
});

/** Has the PC keep a copy. `tell` hears how much of it is done, from 0 to 1, and ends it by saying false. */
export async function keepCopy(g: Given, tell: (part: number) => boolean): Promise<Attached | null> {
  if (g.size > LARGEST) throw `${g.name} is larger than ${fmtSize(LARGEST)}, the most that can be attached${WEB ? " here. On the PC itself it can be more" : ""}.`;
  if (g.files.length > IN_FOLDER) throw `The folder ${g.name} holds more than ${IN_FOLDER} files. Start a new chat with Add folder to work in it.`;
  const about = `${g.folder ? `folder, ${g.files.length} ${g.files.length === 1 ? "file" : "files"}, ` : ""}${fmtSize(g.size)}`;
  const { id, name } = await invoke<Attached>("attach_new", { name: g.name, size: g.size, folder: g.folder });
  try {
    let done = 0;
    for (const { path, file } of g.files) {
      if (!file) throw unread(g.name);
      if (g.folder) await invoke("attach_open", { id, name, path });
      for (let at = 0; at < file.size; at += PIECE) {
        const piece = file.slice(at, at + PIECE);
        const bytes = await (WEB ? asText(piece) : piece.arrayBuffer().then((b) => new Uint8Array(b))).catch((e) => { throw unread(file.name, e); });
        if (WEB) await invoke("attach_part", { id, at, data: bytes as string });
        else await invoke("attach_part", bytes as Uint8Array, { headers: { id, at: `${at}` } });
        done += piece.size;
        if (!tell(done / g.size)) { discard({ id, name, about }); return null; }
      }
    }
    return { id, name, about };
  } catch (e) {
    discard({ id, name, about });
    throw e;
  }
}
/** Lets go of a copy that waits. One in the folder of a chat stays, as an earlier message may speak of it. */
export const discard = (f: Attached) => { if (f.id && !f.path) invoke("attach_drop", { id: f.id }).catch(() => {}); };
/** Puts the copies into the folder of a chat. */
export const place = (folder: string, files: Attached[]): Promise<Attached[]> => (files.length ? invoke<Attached[]>("attach_place", { folder, files: files.map((f) => ({ ...f })) }) : Promise.resolve([]));
