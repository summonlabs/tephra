// The panel beside the chat: what Tephra did for the last request, in a few plain lines, with one button that takes its files back.
import { Button } from "@opencode/ui/button";
import { createEffect, createMemo, createRoot, createSignal, Index, mapArray, onCleanup, Show, untrack } from "solid-js";
import { WEB } from "./bridge";
import { type Act, acts, going, type Line, lines, spans, summary, took } from "./did";
import "./did.css";
import { jobOf, undoWork } from "./own";
import { kept } from "./kept";
import { panel } from "./panel";
import { Tool } from "./parts";
import { change, settings } from "./settings";
import { current, type Item, state } from "./store";
import { doing, turns } from "./Turn";
import { jobRequests, type Kept, requests, turnsOf } from "./undo";

/** What the chat keeps at the least, and what the panel takes with its edge. */
const CHAT = 520, WIDE = 348;
const same = (a: unknown[], b: unknown[]) => a.length === b.length && a.every((x, n) => x === b[n]);
const alike = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

const [room, setRoom] = createSignal(false);
/** Looks whether there is room, whenever the window or the list of chats gets another width. */
export function watchRoom() {
  if (WEB) return;
  const side = document.querySelector<HTMLElement>(".app > aside"), look = () => setRoom(innerWidth - (side?.offsetWidth ?? 0) - WIDE >= CHAT);
  const watch = new ResizeObserver(look);
  if (side) watch.observe(side);
  addEventListener("resize", look);
  look();
  onCleanup(() => { watch.disconnect(); removeEventListener("resize", look); });
}

const work = createRoot(() => {
  const live = createMemo(() => !WEB && !!(current()?.turn || current()?.checking));
  /** The steps of the request that is shown: the one under way, or else the last one that did something. */
  const items = createMemo<Item[]>(() => {
    const s = current();
    if (WEB || !s) return [];
    const all = [...turns().values()];
    if (live()) return all.length ? s.items.slice(...all.at(-1)!) : [];
    for (const span of all.reverse()) { const some = s.items.slice(...span); if (some.some((i) => acts(i, doing).some((a) => a.kind !== "at"))) return some; }
    return [];
  }, [], { equals: same });
  // An answer grows many times a second. Each step is looked at by itself and only for what it is, never for its text or output.
  const each = createMemo(mapArray(items, (i) => createMemo<Act[]>(() => acts(i, doing), [], { equals: alike })));
  const ids = createMemo<string[]>(() => [...new Set(items().map((i) => i.turnId).filter(Boolean))], [], { equals: same });
  const copies = createMemo<Kept[]>(() => (live() ? [] : kept().turns.filter((k) => ids().includes(k.turn) && !k.undoes.length && k.files.length)), [], { equals: same });
  const shown = createMemo<Line[]>(() => lines(each().flatMap((a) => a()), copies().flatMap((k) => k.files), live()), [], { equals: alike });
  return { live, items, ids, copies, shown };
});
const has = () => room() && !panel() && !!state.active && work.shown().length > 0;
/** Whether the panel is there. */
export const didShown = () => settings.did && has();

/** Opens the panel again after it was closed. It is there only where the panel would be. */
export const DidButton = () => (
  <Show when={has()}>
    <button class="aside" onClick={() => change({ did: !settings.did })} title={`${settings.did ? "Hide" : "Show"} what Tephra did`} aria-label={`${settings.did ? "Hide" : "Show"} what Tephra did`} aria-pressed={settings.did}>
      <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="1.5" y="2.5" width="13" height="11" rx="2" fill="none" stroke="currentColor" /><path d="M10 2.5v11" stroke="currentColor" /><Show when={settings.did}><path d="M10 3h4v10h-4z" fill="currentColor" opacity=".35" /></Show></svg>
    </button>
  </Show>
);

const canGoBack = (g: Kept[]) => g.some((k) => k.files.some((f) => f.kept));
/** What the button takes back: the whole job if it took more than one request, or else this request. */
function toUndo(): { all: Kept[]; job: boolean } | null {
  const s = current();
  if (!s || s.turn) return null;
  const all = turnsOf(s.items), j = jobOf(s), last = j?.last ?? all.at(-1)?.id;
  const job = j && last && work.ids().includes(last) ? jobRequests(kept().turns, s.id, all, j.job, j.last).filter(canGoBack) : [];
  if (job.length > 1) return { all: job.flat(), job: true };
  const mine = requests(kept().turns, s.id, all).filter((g) => canGoBack(g) && g.some((k) => work.ids().includes(k.turn)));
  return mine.length ? { all: mine.flat(), job: false } : null;
}
const Mark = (p: { line: Line }) => <span class="mark"><svg viewBox="0 0 12 12" width="12" height="12" role="img" aria-label={p.line.more !== undefined ? "Earlier" : p.line.done ? "Done" : "Not done"}><path d={p.line.more !== undefined ? "M2.5 6h.01M6 6h.01M9.5 6h.01" : p.line.done ? "M2.5 6.5l2.3 2.3 4.7-5" : "M3 3l6 6M9 3l-6 6"} fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg></span>;

export function Did() {
  let list!: HTMLOListElement;
  const [now, setNow] = createSignal(Date.now()), [busy, setBusy] = createSignal(false);
  createEffect(() => {
    if (!work.live()) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    onCleanup(() => clearInterval(timer));
  });
  // The newest step stays in view while it works.
  createEffect(() => { if (work.live()) { work.shown(); list.scrollTop = list.scrollHeight; } });
  const plan = () => current()?.plan ?? [];
  /** A job counts from its first request on. */
  const times = createMemo<[number, number][]>(() => {
    const s = current(), from = plan().length && s?.job ? s.items.findIndex((i) => i.turnId === s.job) : -1;
    const found = spans(from < 0 ? work.items() : s!.items.slice(from));
    return !found.length && s?.turn && s.began ? [[s.began, 0]] : found;
  }, [], { equals: alike });
  const back = createMemo(toUndo);
  const undone = () => work.copies().length > 0 && work.copies().every((k) => k.undone);
  const words = () => summary({ live: work.live(), stopped: !!work.items().at(-1)?.stopped, undone: undone(), lost: work.copies().flatMap((k) => k.files).filter((f) => !f.kept).length, secs: took(times(), work.live() ? now() : 0), plan: plan(), lines: work.shown() });
  /** What it does now. After a step that is over, the model thinks about the next one. */
  const doingNow = () => {
    if (state.approvals.some((a) => a.threadId === state.active)) return "Waiting for your answer";
    const last = work.items().at(-1);
    return last && ["commandExecution", "mcpToolCall", "dynamicToolCall", "fileChange"].includes(last.type) && last.status !== "inProgress" ? "Thinking" : going(doing(last));
  };
  const hint = () => {
    const b = back();
    if (!b) return "";
    const also = [...new Set(b.all.flatMap((k) => [...k.gone, ...k.open]))];
    return `Puts the files back as they were before ${b.job ? "the whole job" : "this request"}. It does not take back what was clicked, sent or changed inside programs${also.length ? `, such as ${also.slice(0, 3).join(", ")}` : ""}.`;
  };
  const go = async () => { const turns = untrack(back)?.all.map((k) => k.turn); if (!turns) return; setBusy(true); try { await undoWork(turns); } finally { setBusy(false); } };
  return (
    <section class="did" aria-label="What Tephra did">
      <header><h2>What Tephra did</h2><Tool icon="close" label="Close what Tephra did" title="Close. The button at the top opens it again" onClick={() => change({ did: false })} /></header>
      <p class="sum">{words()}</p>
      <ol ref={list}>
        <Index each={work.shown()}>{(l) => <li classList={{ not: !l().done || l().more !== undefined }}><Mark line={l()} /><div><div class="title">{l().title}</div><Show when={l().note}><div class="about">{l().note}</div></Show></div></li>}</Index>
        <Show when={work.live()}><li class="now"><span class="mark" aria-hidden="true"><i /></span><div><div class="title">{doingNow()}</div></div></li></Show>
      </ol>
      <Show when={back()}><Button class="back" disabled={busy()} title={hint()} onClick={go}><svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M5.5 3L2.5 6l3 3M2.5 6h7a3.5 3.5 0 0 1 0 7H7" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" /></svg>Undo everything</Button></Show>
    </section>
  );
}
