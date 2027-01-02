// Tells the user's words from Tephra's own voice, which a microphone without headphones hears as well.
const NUMBER = /^\p{Sc}?\d|^(?:zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|(?:thir|four|fif|six|seven|eigh|nine)teen|(?:twen|thir|for|fif|six|seven|eigh|nine)ty|hundred|thousand|million|point)$/u;
const bare = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");
/** The words, and how they are compared. A number may be heard as digits or as any words, so all that belongs to one is the same single sign. */
function split(text: string) {
  const words: string[] = [], keys: string[] = [];
  const all = text.split(/\s+/).filter((w) => bare(w)), number = (w?: string) => !!w && NUMBER.test(w.toLowerCase().replace(/[^\p{L}\p{N}\p{Sc}]+$/u, ""));
  all.forEach((w, i) => {
    if (keys.at(-1) === "#" && (number(w) || (/^and$/i.test(w) && number(all[i + 1])))) { words[words.length - 1] += ` ${w}`; return; }
    words.push(w); keys.push(number(w) ? "#" : bare(w));
  });
  return { words, keys };
}

/** What the user may call in between. One such word is enough to be heard while Tephra speaks. */
const HALT = /^(?:stop|wait|quiet|silence|enough|cancel|halt|pause|hush|shush)$/;

/** Whether a word is the user's halt, and not the first half of a word that Tephra is saying, as in "stopper". */
const halts = (k: string, mine: string[]) => HALT.test(k) && !mine.some((m) => m !== k && m.startsWith(k));

/** How many letters have to change to turn one word into the other. */
function apart(a: string, b: string): number {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) row = row.reduce<number[]>((next, _, j) => [...next, j ? Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + +(a[i - 1] !== b[j - 1])) : i], []);
  return row[b.length];
}
/** The same word, or one misheard by a letter or two. Short words have to be the same. */
const alike = (a: string, b: string) => a === b || (Math.min(a.length, b.length) > 3 && !HALT.test(a) && apart(a, b) <= Math.max(a.length, b.length) / 3);

/** The stretch of both that fits best, with a few misheard words in it: the pairs of places where what was heard is what was said. */
function stretch(heard: string[], mine: string[]) {
  type Cell = { score: number; pairs: [number, number][] };
  const none: Cell = { score: 0, pairs: [] };
  let best = none, rows = [Array<Cell>(mine.length + 1).fill(none)];
  for (let i = 1; i <= heard.length; i++) {
    const row = [none];
    for (let j = 1; j <= mine.length; j++) {
      const a = heard[i - 1], b = mine[j - 1];
      let cell = none;
      const take = (from: Cell, add: number, ...pairs: [number, number][]) => { if (from.score + add > cell.score) cell = { score: from.score + add, pairs: pairs.length ? [...from.pairs, ...pairs] : from.pairs }; };
      if (a && b && alike(a, b)) take(rows[i - 1][j - 1], 2, [i - 1, j - 1]); else take(rows[i - 1][j - 1], -1);
      take(rows[i - 1][j], -1);
      take(row[j - 1], -1);
      // One word may be written as two: "ChartBook" and "chart book".
      if (i > 1 && a && b && heard[i - 2] + a === b) take(rows[i - 2][j - 1], 3, [i - 2, j - 1], [i - 1, j - 1]);
      if (j > 1 && a && b && mine[j - 2] + b === a) take(rows[i - 1][j - 2], 3, [i - 1, j - 2], [i - 1, j - 1]);
      row.push(cell);
      if (cell.score > best.score) best = cell;
    }
    rows.push(row);
  }
  return best.pairs;
}

/** What was heard without what Tephra itself has said. Each of its words counts once, so an answer in the words of the question stays.
 *  While it is still `talking`, one or two words that fit nowhere may be the half of its next one, and wait for the next reading. */
export function withoutEcho(heard: string, said: string, talking = false): string {
  const { words, keys: left } = split(heard), mine = split(said).keys, all = [...mine];
  if (!mine.length || !words.length) return heard;
  let found = false;
  for (;;) {
    const pairs = stretch(left, mine), whole = new Set(pairs.map(([i]) => i)).size === left.filter(Boolean).length;
    if (!pairs.length || (pairs.length < (talking ? 2 : 3) && !whole)) break;
    found = true;
    pairs.forEach(([i, j], n) => {
      const [before, past] = pairs[n - 1] ?? [i, j];
      // Words in between were misheard, unless there are more than Tephra said there, or the user calls.
      if (i - before <= j - past) for (let k = before + 1; k < i; k++) if (!halts(left[k], all)) left[k] = "";
    });
    for (const [i] of pairs) left[i] = "";
    mine.fill("", pairs[0][1], pairs.at(-1)![1] + 1);
  }
  const keep = words.filter((_, i) => left[i]);
  if (!found && !talking) return heard;
  if (keep.some((w) => halts(bare(w), all))) return keep.join(" ");
  return talking && keep.length <= 2 ? "" : keep.join(" ");
}

/** From the word on with which the user calls a halt, or nothing. A word that Tephra says itself, or one like it ("weight", "shop"), is none. What
 *  it still said after the halt is left out. */
export function halted(heard: string, said: string): string {
  // What the model makes of it when Tephra's voice is under it.
  if (/^stuff[.!?]*$/i.test(heard.trim())) heard = "Stop.";
  const { words, keys } = split(heard), mine = split(said).keys;
  const at = keys.findIndex((k) => halts(k, mine) && !mine.some((m) => apart(k, m) <= 1 || (k === "wait" && /^weigh/.test(m))));
  return at < 0 ? "" : [words[at], withoutEcho(words.slice(at + 1).join(" "), said)].filter(Boolean).join(" ");
}

/** An address as it is said: the name of the site. */
const site = (url: string) => url.replace(/^(?:https?:\/\/)?(?:www\.)?([^/\s?#:]+).*$/i, "$1");

/** Of what the model says between two steps only what is done by then. "Opening Settings", "First I'll focus that field" and the like are its way
 *  of working, and made the voice too long (the user, 2027-01-01). */
export const outcome = (text: string) => text.replace(/\s+/g, " ").split(/(?<=[.!?])\s+|\s+[—–]\s+/)
  .filter((s) => s.length < 160 && (/^\W*(?:done|sent|saved|deleted|finished|written|stopped)\b/i.test(s) || /\b(?:is|are) (?:now|done|set|ready|finished|complete)\b/i.test(s)) && !/\b(?:i'll|i will|let me|i'm going|next|first|before|once|until|if)\b/i.test(s.replace(/’/g, "'")))
  .map((s) => (/[.!?]$/.test(s) ? s : `${s}.`)).join(" ");

/** An answer as it is read aloud: without marks, code and tables, links and files by their names. All of it is read, as the user can stop it
 *  with a word: cut after 320 letters, a talk about a sheet ended with its title. Only something endless is cut. */
export function aloud(text: string, most = 6000): string {
  const plain = text.replace(/```[\s\S]*?(?:```|$)/g, "\n").replace(/^[ \t]*\|.*$/gm, "").replace(/^.*\|.*\n[ \t]*:?-{2,}:?[ \t]*\|.*(?:\n.*\|.*)*/gm, "").replace(/^[ \t]*(?:[-*_][ \t]*){3,}$/gm, "")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ").replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/<?\b(https?:\/\/[^\s<>)\]]*[^\s<>)\].,;:!?])>?/g, (_, url) => site(url))
    .replace(/`([^`\n]*)`/g, "$1").replace(/(?:\b[A-Za-z]:|\\)\\(?:[^\\/:*?"<>|\r\n]+\\)*([^\\/:*?"<>|\s]+)/g, "$1")
    .replace(/(?<=[\d)]) ?% ?/g, " percent ").replace(/(?<=\s)\+(?=\s)/g, "plus").replace(/(?<=\s)=(?=\s)/g, "equals").replace(/(?<=\s)[×](?=\s)/g, "times")
    .replace(/^\s*(?:[-*+]|\d+\.|#+|>)\s+/gm, "").replace(/<\/?[a-z][^>\n]*>/gi, " ").replace(/[*`~|#]+|(?<![\p{L}\p{N}])_+|_+(?![\p{L}\p{N}])/gu, "")
    .replace(/\p{Extended_Pictographic}\uFE0F?/gu, "").trim().replace(/\s*\n+\s*/g, ". ").replace(/([.!?:,;])\s*\.(?=\s|$)/g, "$1").replace(/\s+/g, " ").replace(/ (?=[.,;:!?])/g, "").trim();
  if (!/[\p{L}\p{N}]/u.test(plain)) return text.trim() ? "The answer is in the chat." : "";
  if (plain.length <= most) return plain;
  const cut = plain.slice(0, most), end = Math.max(cut.lastIndexOf(". "), cut.lastIndexOf("! "), cut.lastIndexOf("? "));
  return end > 60 ? cut.slice(0, end + 1) : `${cut.slice(0, cut.lastIndexOf(" "))}…`;
}
