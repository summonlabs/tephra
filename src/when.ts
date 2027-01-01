// When a scheduled task is due. It is kept as the time on the clock and not as a moment, so it stays at 8 in summer, in winter and
// in another country. Nothing is imported here, so that all of it can be tried without the window.

/** The times on the clock, and the days: some of the week (0 is Sunday), one of the month, or a single date. Otherwise every day. */
export type When = { at: string[]; days?: number[]; month?: number; date?: string };
/** What was dealt with last: up to which moment, and which time on the clock. */
export type Seen = { when: When; seen: number; done: string };

const DAY = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const two = (n: number) => String(n).padStart(2, "0");
const dateOf = (d: Date) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
/** A moment as the clock on the wall shows it: 2026-12-31 08:00. */
export const onClock = (ms: number) => { const d = new Date(ms); return `${dateOf(d)} ${two(d.getHours())}:${two(d.getMinutes())}`; };

/** The moments of one day, `n` days from the one of `from`. A time that summer time leaves out comes an hour later, and one that
 * the clock shows twice counts the first time. */
function ofDay(w: When, from: number, n: number): number[] {
  const f = new Date(from), d = new Date(f.getFullYear(), f.getMonth(), f.getDate() + n), end = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  const fits = w.date ? w.date === dateOf(d) : w.month ? d.getDate() === Math.min(w.month, end) : !w.days?.length || w.days.includes(d.getDay());
  return fits ? w.at.map((t) => { const [h, m] = t.split(":").map(Number); return new Date(d.getFullYear(), d.getMonth(), d.getDate(), h, m).getTime(); }) : [];
}
/** Two months hold every kind of day. A single date is gone to at once. */
const FAR = 62;
const dayOf = (date: string) => { const [y, m, d] = date.split("-").map(Number); return new Date(y, m - 1, d).getTime(); };
function look(w: When, from: number, way: 1 | -1, fits: (t: number) => boolean): number | null {
  for (let n = 0; n <= (w.date ? 0 : FAR); n++) {
    const found = ofDay(w, w.date ? dayOf(w.date) : from, n * way).filter(fits);
    if (found.length) return way > 0 ? Math.min(...found) : Math.max(...found);
  }
  return null;
}
/** The first time after a moment, or null if there is none any more. */
export const next = (w: When, after: number) => look(w, after, 1, (t) => t > after);
/** The latest time up to a moment. */
export const last = (w: When, until: number) => look(w, until, -1, (t) => t <= until);

/** The time that has come and was not dealt with, and one before it that was passed over. However many were missed, only the latest counts. */
export function due(t: Seen, now: number): { slot: number; missed: number | null } | null {
  const slot = last(t.when, now);
  if (slot === null || slot <= t.seen || onClock(slot) === t.done) return null;
  const before = last(t.when, slot - 1);
  return { slot, missed: before !== null && before > t.seen && onClock(before) !== t.done ? before : null };
}
/** A clock that ran ahead and was put right would otherwise keep a task waiting until it is that late again. */
export const mended = (seen: number, now: number) => (seen > now + 60_000 ? now : seen);

const list = (all: string[]) => (all.length > 1 ? `${all.slice(0, -1).join(", ")} and ${all.at(-1)}` : all[0] ?? "");
export function whenWords(w: When): string {
  const days = [...(w.days ?? [])].sort((a, b) => (a || 7) - (b || 7)), key = days.join("");
  const on = w.date ? `On ${w.date}` : w.month ? `On day ${w.month} of each month` : !key || key.length === 7 ? "Every day" : key === "12345" ? "Monday to Friday" : key === "60" ? "Saturday and Sunday" : list(days.map((d) => DAY[d]));
  return `${on} at ${list(w.at)}`;
}

/** 8, 8:30, 08:30, 8 am, 5.30 pm. */
export function readTime(said: string): string {
  const m = said.trim().toLowerCase().match(/^(\d{1,2})(?:[:.](\d{2}))?\s*(am|pm|a\.m\.|p\.m\.)?$/);
  let h = m ? Number(m[1]) : 99;
  const min = Number(m?.[2] ?? 0), half = m?.[3]?.[0];
  if (half) h = h < 1 || h > 12 ? 99 : (h % 12) + (half === "p" ? 12 : 0);
  if (h > 23 || min > 59) throw `${said || "Nothing"} is no time. Write it like 08:00.`;
  return `${two(h)}:${two(min)}`;
}
export function readDays(said: string[]): number[] {
  const all = said.flatMap((d) => {
    const w = d.trim().toLowerCase();
    if (/^(every day|daily|all)$/.test(w)) return [0, 1, 2, 3, 4, 5, 6];
    if (/^(weekdays?|workdays?)$/.test(w)) return [1, 2, 3, 4, 5];
    if (/^weekends?$/.test(w)) return [6, 0];
    const n = w.length > 1 ? DAY.findIndex((name) => name.toLowerCase().startsWith(w.slice(0, 3))) : -1;
    if (n < 0) throw `${d} is no day of the week.`;
    return [n];
  });
  return [...new Set(all)].sort();
}
/** What the model or the user wrote, as a rule. `was` is the one it changes, whose parts stay where nothing is said about them. */
export function readWhen(a: { times?: string[]; days?: string[]; month_day?: number; date?: string; in_minutes?: number }, now: number, was?: When): When {
  if (a.in_minutes !== undefined) {
    if (!(a.in_minutes >= 1 && a.in_minutes <= 525_600)) throw "in_minutes has to be 1 or more.";
    // The clock has no seconds here, so it is never earlier than asked for.
    const at = onClock(Math.ceil((now + a.in_minutes * 60_000) / 60_000) * 60_000);
    return { date: at.slice(0, 10), at: [at.slice(11)] };
  }
  const at = a.times?.length ? [...new Set(a.times.map(readTime))].sort() : was?.at;
  if (!at) throw "The time is missing.";
  if (at.length > 24) throw "That is more than 24 times a day.";
  if (a.date) {
    const word = a.date.trim().toLowerCase(), day = new Date(now);
    const date = word === "today" ? dateOf(day) : word === "tomorrow" ? dateOf(new Date(day.getFullYear(), day.getMonth(), day.getDate() + 1)) : word;
    if (!/^\d{4}-\d{2}-\d{2}$/.test(date) || dateOf(new Date(dayOf(date))) !== date) throw `${a.date} is no date. Write it like 2027-01-31.`;
    if (next({ at, date }, now) === null) throw `That time is over: it is ${onClock(now)} now.`;
    return { at, date };
  }
  if (a.month_day !== undefined) {
    if (!Number.isInteger(a.month_day) || a.month_day < 1 || a.month_day > 31) throw "month_day has to be 1 to 31.";
    return { at, month: a.month_day };
  }
  if (a.days?.length) { const days = readDays(a.days); return days.length === 7 ? { at } : { at, days }; }
  if (was) {
    // A single date that is over would never come again with only another time.
    if (was.date && next({ ...was, at }, now) === null) throw `That time is over: it is ${onClock(now)} now. Give a date.`;
    return { ...was, at };
  }
  return { at };
}
