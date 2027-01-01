// What the panel "What Tephra did" says: the steps of a request, folded to a few lines. The words for a step come from the chat
// (`doing` in Turn.tsx) and only change their tense here. What was refused or failed is never told as done. No imports, so
// tests/did.mjs can run it.
type Item = { id: string; type: string; [key: string]: any };
type Words = (i: Item) => string;
/** One thing the model did. `how` is how it ended: "open" means that it still goes on. */
export type Act = { kind: "at" | "screen" | "typed" | "command" | "file" | "other"; words: string; how: "done" | "failed" | "declined" | "open"; where?: string; text?: string; path?: string };
/** `more` is there on the line for the steps before the others, and says how many of them were not done. */
export type Line = { title: string; note: string; done: boolean; more?: number };

/** How the screen's tools say that something was not carried out, the same as HELD in computer.rs. Their answer counts as completed. */
const HELD = /It was not clicked|The key was not pressed|was not used|Nothing was|NOT CARRIED OUT|There is nothing called|things fit "|Only a part was typed/;
/** The words of an answer. The engine often gives all of it, with the picture first, as JSON in a single text. */
function saidIn(content: any[]): string {
  const said = content.map((c) => c.text ?? "").filter(Boolean).join("\n");
  if (!said.startsWith('{"content"')) return said;
  try { return JSON.parse(said).content.map((c: any) => c.text ?? "").filter(Boolean).join("\n"); } catch { return ""; }
}
/** How many steps of an action on the screen were carried out, by its answer. Undefined if there is none. */
export function wentOf(i: Item): number | undefined {
  if (i.status !== "completed") return 0;
  if (!i.result) return undefined;
  const said = saidIn(i.result.content ?? []).slice(0, 400), all = i.tool === "steps" ? i.arguments?.steps?.length ?? 0 : 1;
  if (!said) return undefined;
  const part = said.match(/Did (\d+) of \d+ steps, then stopped/);
  if (part) return Math.min(all, +part[1]);
  return !/All \d+ steps done/.test(said) && HELD.test(said) ? 0 : all;
}

/** The words of the chat in the past, and while it goes on. */
const VERBS: Record<string, [string, string]> = Object.fromEntries([
  "Open Opened Opening", "Place Placed Placing", "Work Worked Working", "Wait Waited Waiting", "Click Clicked Clicking", "Right-click Right-clicked Right-clicking",
  "Double-click Double-clicked Double-clicking", "Type Typed Typing", "Press Pressed Pressing", "Scroll Scrolled Scrolling", "Read Read Reading", "Put Put Putting", "Use Used Using",
  "Point Pointed Pointing", "Move Moved Moving", "Drag Dragged Dragging", "Look Looked Looking", "Start Started Starting", "Name Named Naming", "Pin Pinned Pinning", "Unpin Unpinned Unpinning",
  "Archive Archived Archiving", "Bring Brought Bringing", "Sort Sorted Sorting", "Set Set Setting", "Watch Watched Watching", "Forget Forgot Forgetting", "Keep Kept Keeping", "Delete Deleted Deleting",
  "Change Changed Changing", "Schedule Scheduled Scheduling", "Run Ran Running", "Build Built Building", "Install Installed Installing", "Take Took Taking", "Check Checked Checking",
  "Download Downloaded Downloading", "Unpack Unpacked Unpacking", "Update Updated Updating", "Remove Removed Removing", "Edit Edited Editing", "Make Made Making", "Stop Stopped Stopping",
  "Try Tried Trying", "Search Searched Searching", "Write Wrote Writing",
].flatMap((v) => { const [now, past, going] = v.split(" "); return [[now, [past, going]], [going, [past, going]]]; }));
const turned = (words: string, n: 0 | 1) => words.replace(/^Wait, and press (.*) whenever it shows up$/, "Wait to press $1").replace(/^[\w-]+/, (v) => VERBS[v]?.[n] ?? v);
export const knows = (words: string) => (words.match(/^[\w-]+/)?.[0] ?? "") in VERBS;
export const past = (words: string) => turned(words, 0);
export const going = (words: string) => turned(words, 1);

const name = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
const short = (s: string, n = 100) => { const one = s.replace(/\s+/g, " ").trim(); return one.length > n ? `${one.slice(0, n - 1)}…` : one; };
/** The program in the title of a window, such as Excel in "Costs.xlsx - Excel". */
const program = (title: string) => short(title.split(/\s[-—–]\s/).pop()!, 60);
const few = (all: string[], n = 3) => (all.length > n ? `${all.slice(0, n).join(", ")} and ${all.length - n} more` : all.join(", "));
const times = (n: number) => (n === 2 ? "twice" : `${n} times`);

/** What only looks, waits or moves the mouse is no step for a person. */
const IDLE = new Set(["see", "controls", "wait", "move", "scroll", "point_out"]);
const ENDED: Record<string, Act["how"]> = { completed: "done", inProgress: "open", declined: "declined" };

/** What one step of the chat comes to. */
export function acts(i: Item, words: Words): Act[] {
  const how = ENDED[i.status] ?? "failed";
  if (i.type === "fileChange") return (i.changes ?? []).map((c: any): Act => ({ kind: "file", words: c.kind?.type === "add" ? "Make" : c.kind?.type === "delete" ? "Delete" : "Edit", how, path: c.path }));
  if (i.type === "commandExecution") { const w = words(i); return /^(Looking|Reading)\b/.test(w) ? [] : [{ kind: "command", words: w, how }]; }
  if (i.type === "webSearch") return [{ kind: "command", words: words(i), how: i.status ? how : "done" }];
  if (i.type === "mcpToolCall" && i.server === "computer") {
    const batch = i.tool === "steps", list: any[] = batch ? i.arguments?.steps ?? [] : [{ ...i.arguments, do: i.tool }], out: Act[] = [];
    // Without its answer nobody knows whether an action was carried out, so nothing is said about it.
    if (how === "done" && i.went === undefined) return [];
    for (const [n, s] of list.entries()) {
      // The window is said once for all that was done in it.
      const bare = s.do === "window" ? s : { ...s, window: undefined };
      const done = how === "done" && n < i.went, where = s.window ? program(String(s.window)) : undefined;
      if (s.do === "work_in") { if (done && where) out.push({ kind: "at", words: "", how: "done", where }); }
      else if (!IDLE.has(s.do)) out.push({ kind: s.do === "type" ? "typed" : s.do === "window" ? "other" : "screen", words: words({ ...i, arguments: batch ? { steps: [bare] } : bare }).replace(/ into $/, " into a field"), how: done ? "done" : how === "open" ? "open" : "failed", where, text: s.do === "type" ? String(s.text ?? "") : undefined });
      // What comes after the step that stopped it was never tried.
      if (how !== "open" && !done) break;
    }
    return out;
  }
  if (i.type === "mcpToolCall" || i.type === "dynamicToolCall") { const w = words(i); return /^(Look|Read|Wait)\b/.test(w) ? [] : [{ kind: i.server === "tephra" ? "other" : "command", words: w, how }]; }
  return [];
}

type Files = { path: string; kind: "new" | "changed" | "deleted" | "moved" }[];
const KEPT = { new: "Saved", changed: "Changed", deleted: "Deleted", moved: "Moved" };
const MOST = 10;
/** Keys such as Enter and Tab say little beside what was typed and clicked. */
const told = (parts: string[]) => { const more = parts.filter((p) => !p.startsWith("Pressed ")); return more.length ? more : parts; };
/** The lines of the panel. `files` are those Tephra saw change, which also tells what was saved in a program. */
export function lines(all: Act[], files: Files = [], live = false): Line[] {
  type Row = Line & { good: number; bad: number; parts?: string[]; typed?: string[]; only?: boolean; where?: string; path?: string };
  const rows = new Map<string, Row>();
  const row = (key: string): Row => { let r = rows.get(key); if (!r) rows.set(key, (r = { title: "", note: "", done: true, good: 0, bad: 0 })); return r; };
  let at = "";
  for (const a of all) {
    if (a.how === "open" && live) continue;
    if (a.where && a.how === "done") at = a.where;
    if (a.kind === "at") continue;
    const ok = a.how === "done", why = a.how === "declined" ? "Not allowed, so not done" : a.how === "open" ? "Stopped before it was done" : "Not done";
    if (a.kind === "file" || a.kind === "command") {
      const r = row(`${a.kind} ${a.path?.toLowerCase() ?? a.words}`), again = r.good > 0;
      ok ? r.good++ : r.bad++;
      // The last try counts. A file that was made and then edited is still one that was made.
      if (a.path) {
        r.path = a.path;
        if (ok) Object.assign(r, { done: true, note: "", title: again && a.words === "Edit" ? r.title : `${past(a.words)} ${name(a.path)}` });
        else if (!again) Object.assign(r, { done: false, title: `${a.words} ${name(a.path)}`, note: why });
      } else if (ok) Object.assign(r, { done: true, title: past(a.words), note: [r.good + r.bad > 1 && times(r.good + r.bad), r.bad && `${r.bad} with an error`].filter(Boolean).join(", ") });
      else Object.assign(r, { done: false, title: a.words, note: a.how === "failed" ? "Ended with an error" : why });
      continue;
    }
    if (!ok) { const r = row(`not ${a.words}`); Object.assign(r, { done: false, title: short(a.words), note: ++r.bad > 1 ? `${why}, tried ${times(r.bad)}` : why }); continue; }
    rows.delete(`not ${a.words}`);
    if (a.kind === "other") { Object.assign(row(`did ${a.words}`), { title: short(past(a.words)) }); continue; }
    const r = row(`in ${(a.where ?? at).toLowerCase()}`), said = short(past(a.words), 60);
    r.where = a.where ?? at;
    if (!(r.parts ??= []).includes(said)) r.parts.push(said);
    if (a.text !== undefined) (r.typed ??= []).push(short(a.text, 40));
    r.only = (r.only ?? true) && a.kind === "typed";
  }
  for (const r of rows.values()) if (r.parts) {
    const some = r.parts.length > 1;
    r.title = !some ? r.parts[0] : r.only ? `Typed${r.where ? ` in ${r.where}` : ""}` : r.where ? `Worked in ${r.where}` : "Used the screen";
    r.note = !some ? (r.where ? `In ${r.where}` : "") : r.only ? few(r.typed!) : few(told(r.parts).map((p, n) => (n ? p[0].toLowerCase() + p.slice(1) : p)));
  }
  const flat = (p: string) => p.replace(/\//g, "\\").toLowerCase(), known = [...rows.values()].filter((r) => r.path && r.done).map((r) => flat(r.path!));
  for (const f of files) if (!known.some((k) => k === flat(f.path) || flat(f.path).endsWith(`\\${k}`))) Object.assign(row(`kept ${flat(f.path)}`), { title: `${KEPT[f.kind]} ${name(f.path)}`, path: f.path });
  let out = [...rows.values()];
  const many = out.filter((r) => r.path && r.done);
  if (many.length > 3) out = out.flatMap((r) => (r === many[0] ? [{ ...r, title: `Changed ${many.length} files`, note: few(many.map((m) => name(m.path!))) }] : many.includes(r) ? [] : [r]));
  const before = out.length > MOST ? out.splice(0, out.length - MOST + 1) : [], not = before.filter((r) => !r.done).length;
  if (before.length) out.unshift({ good: 0, bad: 0, title: `${before.length} earlier steps`, note: not ? `${not} of them not done` : few(before.map((r) => r.title), 2), done: !not, more: not });
  return out.map(({ title, note, done, more }) => (more === undefined ? { title, note, done } : { title, note, done, more }));
}

/** When each piece of work began and ended, as the chat counts it: the days between two of them are not work. */
export function spans(items: Item[]): [number, number][] {
  const out = new Map<string, [number, number]>();
  for (const i of items) {
    if (!i.turnId || !i.startedAtMs) continue;
    const s = out.get(i.turnId);
    if (s) s[1] = Math.max(s[1], i.completedAtMs ?? 0); else out.set(i.turnId, [i.startedAtMs, i.completedAtMs ?? 0]);
  }
  return [...out.values()];
}
/** The seconds of work. What is under way counts up to `now`. */
export const took = (all: [number, number][], now = 0) => all.reduce((n, [from, to], at) => n + Math.max(0, (now && at === all.length - 1 ? now : to) - from), 0) / 1000;
export function duration(s: number): string {
  const n = Math.round(s), m = Math.floor(n / 60);
  return n < 1 ? "under a second" : n < 60 ? `${n} second${n === 1 ? "" : "s"}` : m < 60 ? `${m} min${n % 60 ? ` ${n % 60} s` : ""}` : `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}`;
}
/** The line under the heading. */
export function summary(p: { live: boolean; stopped: boolean; undone: boolean; /** Files of which there was no copy to put back. */ lost: number; secs: number; plan: { status: string }[]; lines: Line[] }): string {
  const time = p.secs ? duration(p.secs) : "", done = p.plan.filter((x) => x.status === "completed").length, not = p.lines.reduce((n, l) => n + (l.more ?? (l.done ? 0 : 1)), 0);
  if (p.undone) return p.lost ? `Undone, except ${p.lost === 1 ? "one file" : `${p.lost} files`} without a copy` : "Undone. The files were put back";
  if (p.plan.length) return `${done} of ${p.plan.length} done${time ? `${p.live ? " after" : " in"} ${time}` : ""}`;
  if (p.live) return time ? `Working for ${time}` : "Working";
  return `${p.stopped ? "Stopped" : "Done"}${time ? `${p.stopped ? " after" : " in"} ${time}` : ""}${not && !p.stopped ? `, ${not === 1 ? "one step" : `${not} steps`} not done` : ""}`;
}
