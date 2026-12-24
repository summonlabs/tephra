// What every chat has around its messages: copy, go back, find, and a closer look at pictures. After OpenCode's timeline.
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { Tool } from "./parts";

/** Copies text; the icon turns into a tick for a moment, so the press shows it worked. */
export function Copy(p: { text: () => string; label: string }) {
  const [state, setState] = createSignal<"" | "done" | "failed">("");
  let timer = 0;
  onCleanup(() => clearTimeout(timer));
  const copy = async (e: MouseEvent) => {
    e.stopPropagation();
    setState(await navigator.clipboard.writeText(p.text()).then(() => "done" as const, () => "failed" as const));
    clearTimeout(timer);
    timer = window.setTimeout(() => setState(""), 1600);
  };
  const says = () => (state() === "done" ? "Copied" : state() === "failed" ? "Could not copy" : p.label);
  return <IconButton size="small" variant="ghost-muted" icon={<Icon name={state() === "done" ? "check" : "copy"} />} aria-label={says()} title={says()} onClick={copy} />;
}

/** Just now, 5m ago, 3h ago, then the date. */
export function ago(ms: number, now: number): string {
  const m = Math.floor((now - ms) / 60_000);
  if (m < 1) return "Just now";
  if (m < 60) return `${m}m ago`;
  if (m < 24 * 60) return `${Math.floor(m / 60)}h ago`;
  return new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

const [picture, setPicture] = createSignal("");
export const enlarge = setPicture;
export function Viewer() {
  const keys = (e: KeyboardEvent) => { if (picture() && e.key === "Escape") { e.preventDefault(); e.stopPropagation(); setPicture(""); } };
  onMount(() => addEventListener("keydown", keys, true));
  onCleanup(() => removeEventListener("keydown", keys, true));
  return (
    <Show when={picture()}>
      <div class="viewer" role="dialog" aria-label="Image" onClick={() => setPicture("")}><img src={picture()} alt="" /></div>
    </Show>
  );
}

/** Finds text in the open session and marks it, without touching the page itself. */
export function Find(p: { in: () => HTMLElement; close: () => void }) {
  let box!: HTMLInputElement;
  const [hits, setHits] = createSignal<Range[]>([]);
  const [at, setAt] = createSignal(0);
  const marks = (CSS as any).highlights as Map<string, unknown>, Mark = (window as any).Highlight;
  const clear = () => { marks.delete("found"); marks.delete("found-now"); };
  const go = (n: number) => {
    const all = hits();
    if (!all.length) return clear();
    setAt((n + all.length) % all.length);
    marks.set("found", new Mark(...all));
    marks.set("found-now", new Mark(all[at()]));
    all[at()].startContainer.parentElement?.scrollIntoView({ block: "center" });
  };
  const search = () => {
    const want = box.value.toLowerCase(), out: Range[] = [];
    if (want) {
      const walk = document.createTreeWalker(p.in(), NodeFilter.SHOW_TEXT);
      for (let node = walk.nextNode(); node && out.length < 2000; node = walk.nextNode()) {
        const text = node.textContent!.toLowerCase();
        for (let i = text.indexOf(want); i >= 0; i = text.indexOf(want, i + want.length)) {
          const r = document.createRange();
          r.setStart(node, i);
          r.setEnd(node, i + want.length);
          out.push(r);
        }
      }
    }
    setHits(out);
    go(out.length - 1);
  };
  onMount(() => { box.focus(); });
  onCleanup(clear);
  return (
    <div class="find-bar" role="search">
      <input ref={box} aria-label="Find in this session" placeholder="Find in this session" onInput={search}
        onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); go(at() + (e.shiftKey ? -1 : 1)); } if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); p.close(); } }} />
      <span class="dim">{hits().length ? `${at() + 1} of ${hits().length}` : box?.value ? "None" : ""}</span>
      <Tool icon="chevron-down" class="up" label="Previous match" title="Previous (Shift+Enter)" onClick={() => go(at() - 1)} />
      <Tool icon="chevron-down" label="Next match" title="Next (Enter)" onClick={() => go(at() + 1)} />
      <Tool icon="close" label="Close find" title="Close (Esc)" onClick={p.close} />
    </div>
  );
}
