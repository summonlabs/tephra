// What was worked on, so that "go back to the pi sheet" finds it: also a day later, from another chat, and after a summary. A list of points
// (plan.ts) is there only for a long job; most work has none. No imports, so tests/trail.mjs can run it.
export type Work = { chat: string; title: string; at: number; /** What the user asked for. */ ask: string; /** The window it was done in last. */ where: string; /** What the model said last. */ last: string; /** What its list had left. */ left: string[]; /** It ended by itself, and nothing was left. */ whole: boolean };
type Store = Record<string, any>;
const PLACE = "trail", MOST = 80;

/** Words with which somebody takes up something from before. */
const BACK = /\b(?:(?:go|get|going|getting|switch|return)(?: (?:right|straight))? back (?:to|on|into)|return to|(?:continue|resume|carry on|pick(?: \w+)? (?:back )?up|keep (?:going|working)|go on|finish)\b(?! (?:reading|talking))|where (?:we|you|i) (?:left|stopped|were)|(?:we|you|i) (?:started|began|were (?:doing|working on|making))\b.*\b(?:before|earlier|yesterday|last))/i;
/** Those that mean the newest one if nothing else is named. */
const LAST = /\b(?:where (?:we|you|i) (?:left|stopped|were)|what (?:we|you) were (?:doing|working on|making))/i;
const STOP = new Set(`to go in of it is at by or if as an we me my he she do did be so no up us am the and then that this these those with for from into onto some any all can could would will you your please make sure have has had get got put set also just want need like let they its our out off one too not are
  was were been there here what when which who how now going back continue resume carry keep finish pick work working where left stopped doing before earlier yesterday last thing stuff file window open return switch start started began right okay yes tephra new again more about`.split(/\s+/));
const keys = (text: string) => new Set((text.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []).filter((w) => w.length > 1 && !STOP.has(w)).map((w) => (w.length > 4 ? w.replace(/(?:ing|ed|es|s|e)$/, "") : w.replace(/(?<=..)s$/, ""))));
/** What one program is called, and what people say for it. */
const SAME: [RegExp, string][] = [[/\bexcel\b|\bcalc\b|\.xlsx?\b|\.csv\b|\.ods\b/i, " sheet spreadsheet table excel"], [/\bword\b|\bwriter\b|\.docx?\b|\.odt\b/i, " document letter text word"], [/powerpoint|\.pptx?\b/i, " slides presentation"], [/\bpaint\b|\.png\b|\.jpe?g\b/i, " drawing picture paint"]];
const wide = (w: Work) => keys([w.ask, w.where, w.title, w.last, ...w.left].join(" ") + SAME.filter(([is]) => is.test(w.where)).map(([, as]) => as).join(""));

const short = (s: string, n: number) => { const one = s.replace(/\s+/g, " ").trim(); return one.length > n ? `${one.slice(0, n - 1)}…` : one; };
export function readTrail(store: Store): Work[] { try { const all = JSON.parse(store[PLACE] ?? "[]"); return Array.isArray(all) ? all.filter((w) => w?.chat && typeof w.ask === "string" && Array.isArray(w.left)) : []; } catch { return []; } }
/** Writes work down. A second request about the same window in the same chat is the same work, and its first words say best what it is. */
export function keepWork(store: Store, w: Work) {
  const now = { ...w, ask: short(w.ask, 300), last: short(w.last, 300), where: short(w.where, 120), left: w.left.slice(0, 12).map((s) => short(s, 120)) };
  const old = readTrail(store), before = old.findLast((o) => o.chat === w.chat && o.where === now.where && w.at - o.at < 3_600_000);
  if (before && !before.ask.includes(now.ask)) now.ask = before.ask.length < 500 ? `${before.ask} / ${now.ask}` : before.ask;
  else if (before) now.ask = before.ask;
  store[PLACE] = JSON.stringify([...old.filter((o) => o !== before), now].slice(-MOST));
}
export function forgetWork(store: Store, chat: string) { const all = readTrail(store), rest = all.filter((w) => w.chat !== chat); if (rest.length < all.length) store[PLACE] = JSON.stringify(rest); }

/** The work that these words may mean, the best first. */
export function meantBy(text: string, all: Work[]): Work[] {
  if (text.length > 400 || !BACK.test(text)) return [];
  const want = keys(text), newest = [...all].sort((a, b) => b.at - a.at);
  if (!want.size) return LAST.test(text) ? newest.slice(0, 1) : [];
  // A word that is in nearly all of it tells nothing.
  const has = newest.map(wide), worth = (k: string) => 1 / (1 + has.filter((h) => h.has(k)).length);
  const rated = newest.map((w, n) => ({ w, n: [...want].reduce((sum, k) => sum + (has[n].has(k) ? worth(k) : 0), 0) })).filter((r) => r.n > 0), best = Math.max(0, ...rated.map((r) => r.n));
  return rated.filter((r) => r.n >= best * 0.7).sort((a, b) => b.n - a.n || b.w.at - a.w.at).slice(0, 3).map((r) => r.w);
}

const MARK = "[Tephra remembers work from before that may be meant.";
const ago = (ms: number) => { const m = Math.round(ms / 60_000); return m < 2 ? "just now" : m < 90 ? `${m} minutes ago` : m < 36 * 60 ? `${Math.round(m / 60)} hours ago` : `${Math.round(m / 1440)} days ago`; };
/** What goes below the user's words, or nothing. */
export function reminder(text: string, all: Work[], chat: string, now: number): string {
  const found = meantBy(text, all);
  if (!found.length) return "";
  const lines = found.map((w) => `- ${ago(now - w.at)}${w.chat === chat ? "" : `, in the chat "${w.title.replace(/"/g, "'")}"`}: the user asked "${w.ask}".${w.where ? ` It was in the window "${w.where}".` : ""}${w.last ? ` Your last words on it: "${w.last}".` : ""}${w.left.length ? ` Left to do: ${w.left.join("; ")}.` : w.whole ? "" : " It was broken off."}`);
  return `\n\n${MARK} Open it and look how it stands there now, then go on where it stopped. What is done is not done again.${found.length > 1 ? " If you cannot tell which one is meant, ask." : ""}\n${lines.join("\n")}]`;
}
/** A message without that. */
export const unreminded = (text: string) => { const at = text.indexOf(`\n\n${MARK}`); return at < 0 ? text : text.slice(0, at); };
/** The window an answer of the screen's tools speaks of, also when that answer is JSON inside of JSON. */
export const whereIn = (said: string): string => said.match(/Window in front, which gets the keys: (.+?)(?:\. (?:A |It |The |Your )|\\+[nr"]|"|$)/)?.[1] ?? "";
