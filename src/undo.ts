// What belongs together when the model's work on files is undone, and what the user and the model are told about it. What can be
// put back is decided in keep.rs. No imports, so tests/undo.mjs can run it.
export type Kept = {
  turn: string; session: string; began: number; over: boolean; undone: boolean; undoes: string[];
  files: { path: string; kind: "new" | "changed" | "deleted" | "moved"; kept: boolean }[]; gone: string[]; unknown: string[]; open: string[];
};
export type Doubt = "others" | "meanwhile" | "unsaved" | "name";
export type Report = {
  id: string | null; back: string[]; removed: string[]; asks: [string, Doubt][]; held: [string, string, boolean][]; lost: string[];
  failed: [string, string][]; stay: [string, "older" | "unsure"][]; gone: string[]; unknown: string[]; open: string[]; commands: string[];
};
/** The turns a chat consists of, and when each began. */
export function turnsOf(items: { turnId?: string; startedAtMs?: number; at?: number; [key: string]: any }[]) {
  const out = new Map<string, number>();
  for (const i of items) if (i.turnId && !out.has(i.turnId)) out.set(i.turnId, i.startedAtMs ?? i.at ?? 0);
  return [...out].map(([id, began]) => ({ id, began }));
}
/** What something is about: there is a file to put back, or something to say about it. */
const counts = (k: Kept) => !k.undoes.length && !k.undone && !!(k.files.length || k.gone.length || k.open.length || k.unknown.length);
/** The requests of a chat that can be undone, the newest first. `turns` are those of the chat, and when each began. Helpers of the
 * model work in turns of their own, which belong to the request they began in. */
export function requests(all: Kept[], session: string, turns: { id: string; began: number }[]): Kept[][] {
  const own = new Set(turns.map((t) => t.id)), sorted = [...turns].sort((a, b) => a.began - b.began), out = new Map<string, Kept[]>();
  for (const k of all.filter(counts)) {
    if (!own.has(k.turn) && k.session !== session) continue;
    const of = own.has(k.turn) ? k.turn : sorted.findLast((t) => t.began <= k.began)?.id ?? k.turn;
    out.set(of, [...(out.get(of) ?? []), k]);
  }
  return [...out.values()].sort((a, b) => b[0].began - a[0].began);
}

/** The requests of a long job that can be undone, by the turn that began it, up to `last` or to now. */
export function jobRequests(all: Kept[], session: string, turns: { id: string; began: number }[], first: string, last?: string): Kept[][] {
  const when = (id?: string) => turns.find((t) => t.id === id)?.began ?? all.find((k) => k.turn === id)?.began;
  const from = when(first), end = when(last);
  if (from === undefined) return [];
  // The last one goes on until the next one begins, with whatever helpers did in it.
  const next = end === undefined ? undefined : turns.map((t) => t.began).filter((b) => b > end).sort((a, b) => a - b)[0];
  const at = (g: Kept[]) => Math.min(...g.map((k) => turns.find((t) => t.id === k.turn)?.began ?? k.began));
  return requests(all, session, turns).filter((g) => at(g) >= from && (next === undefined || at(g) < next));
}
/** The same as the turns for undoWork. */
export const jobTurns = (...a: Parameters<typeof jobRequests>): string[] => jobRequests(...a).flat().map((k) => k.turn);

const name = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
const list = (all: string[]) => (all.length > 4 ? `${all.slice(0, 3).join(", ")} and ${all.length - 3} more` : all.length > 1 ? `${all.slice(0, -1).join(", ")} and ${all.at(-1)}` : all[0] ?? "");
const WHY: Record<Doubt, string> = {
  others: "was changed by someone else as well", meanwhile: "changed while a command ran that does not name it, and may be your own work",
  unsaved: "had changes that were not saved when the work began, and the copy does not have those", name: "may be another file with the same name",
};
/** What came of it, in a line for the user, and in full for the model. */
export function told(r: Report): { line: string; full: string; ask: boolean } {
  const did = [r.back.length && `Put back ${list(r.back.map(name))}`, r.removed.length && `${r.back.length ? "moved" : "Moved"} ${list(r.removed.map(name))} to the recycle bin`].filter(Boolean).join(", ");
  const ask = !!r.asks.length;
  // One question for all of a kind. With many files it says how many, and the list stands under the request.
  const kinds = [...new Set(r.asks.map((a) => a[1]))].map((d) => ({ d, files: r.asks.filter((a) => a[1] === d).map((a) => name(a[0])) }));
  const asks = kinds.map(({ d, files }) => (files.length > 4 ? `${files.length} files, such as ${files.slice(0, 3).join(", ")}: each ${WHY[d]}` : `${list(files)} ${WHY[d]}`));
  const not = [
    ...asks,
    ...r.held.map(([p, by, unsaved]) => `${name(p)} is open in ${by || "another program"}${unsaved ? " with changes that are not saved" : ""}: close it there without saving, then undo again`),
    ...r.lost.map((p) => `${name(p)} cannot be put back, as there is no copy of it`),
    ...r.stay.map(([p, why]) => `${name(p)} stays where it is, as it ${why === "older" ? "is older than this work and was somewhere else before" : "may be a file that is gone and has no copy"}`),
    ...r.failed.map(([p, why]) => `${name(p)} could not be put back: ${why}`),
    ...r.gone.map((g) => `${g} cannot be undone`),
    ...r.unknown.map((w) => `which file "${w}" is could not be told, so nothing was done there`),
    ...r.open.map((w) => `what was written in "${w}" was not saved, so it is undone there, with Ctrl+Z or by closing it without saving`),
  ];
  const start = did || "No file was put back";
  const paths = [...r.back, ...r.removed, ...r.asks.map((a) => a[0]), ...r.held.map((h) => h[0]), ...r.lost, ...r.stay.map((f) => f[0]), ...r.failed.map((f) => f[0])];
  return {
    ask, line: `${start}${not.length ? `. ${not[0][0].toUpperCase()}${not[0].slice(1)}${not.length > 1 ? `, and ${not.length - 1} more` : ""}` : ""}`,
    full: [
      `${start}.`, ...not.map((n) => `Not undone: ${n}.`),
      paths.length ? `The files: ${[...new Set(paths)].slice(0, 40).join("; ")}${new Set(paths).size > 40 ? `, and ${new Set(paths).size - 40} more, which the user sees under the request` : ""}.` : "",
      r.commands.length ? `Commands ran in ${list(r.commands)}. What they changed outside of that, in folders such as .git or node_modules, or on other computers is not known and not undone.` : "",
      ask ? "Ask the user whether to put those back all the same, and name the files or say how many there are. Only after their yes, call undo again with anyway." : "",
      r.held.some((h) => h[1] === "Notepad") ? "In Notepad close only that tab, and do not save." : "",
    ].filter(Boolean).join("\n"),
  };
}
/** Why a file is asked about, for the list. */
export const why = (d: Doubt) => WHY[d];
/** One request of the list, in a line. */
/** What a request changed, such as "Budget.xlsx and Note.txt (new)". */
export const filesOf = (k: Kept) => list(k.files.map((f) => `${name(f.path)}${f.kind === "changed" ? "" : ` (${f.kind})`}${f.kept ? "" : " (no copy)"}`));
export const inShort = (group: Kept[]) => {
  const files = [...new Set(group.flatMap((k) => k.files.map((f) => `${name(f.path)} (${f.kind}${f.kept ? "" : ", no copy"})`)))], rest = group.flatMap((k) => [...k.gone, ...k.open]);
  return [new Date(group[0].began).toLocaleString(), files.length ? list(files) : "no file on the disk", rest.length ? `also ${list(rest)}` : ""].filter(Boolean).join(": ");
};
