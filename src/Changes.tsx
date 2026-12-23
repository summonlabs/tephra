// Diffs, and the panel that lists every file a request or a whole session changed.
import { Tabs } from "@opencode/ui/tabs";
import { Fold, SidePanel } from "./parts";
import { createMemo, createSignal, For, Show } from "solid-js";
import { languageOf, paintLines } from "./code";
import { panel, setPanel } from "./panel";
import { current } from "./store";

const [view, setView] = createSignal<{ turn: string; changes: any[] } | null>(null);
const [whole, setWhole] = createSignal(false);
export const closeChanges = () => { setView(null); if (panel() === "changes") setPanel(""); };
/** Opens the panel for one request; pressing the same button again closes it. */
export function openChanges(turn: string, changes: any[]) {
  setWhole(false);
  if (panel() === "changes" && view()?.turn === turn) return closeChanges();
  setView({ turn, changes });
  setPanel("changes");
}

export const fileName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

export function shortPath(path: string) {
  const root = current()?.cwd;
  return root && path.toLowerCase().startsWith(root.toLowerCase()) ? path.slice(root.length).replace(/^[\\/]/, "") : path;
}

type Line = { c: "add" | "del" | "hunk" | ""; t: string };
function lines(change: any): Line[] {
  const kind = change.kind?.type;
  const text: string[] = (change.diff ?? "").replace(/\n$/, "").split("\n");
  // Codex sends whole-file text, without markers, for added and deleted files.
  if (kind === "add" || kind === "delete") return text.map((t) => ({ c: kind === "add" ? "add" : "del", t }));
  return text
    .filter((t) => !/^(---|\+\+\+) /.test(t))
    .map((t) => (t.startsWith("@@") ? { c: "hunk", t: "" } : { c: t[0] === "+" ? "add" : t[0] === "-" ? "del" : "", t: t.slice(1) }));
}

export const tally = (changes: any[], c: "add" | "del") => changes.reduce((n, x) => n + lines(x).filter((l) => l.c === c).length, 0);

/** The old and new sides of each part are colored apart, so a removed line cannot upset the colors of the next. */
function painted(change: any) {
  const all = lines(change), language = languageOf(change.path), out: { c: Line["c"]; html: string }[] = [];
  for (let from = 0; from < all.length; ) {
    if (all[from].c === "hunk") { out.push({ c: "hunk", html: "" }); from++; continue; }
    let to = from;
    while (to < all.length && all[to].c !== "hunk") to++;
    const part = all.slice(from, to);
    const side = (skip: Line["c"]) => paintLines(part.filter((l) => l.c !== skip).map((l) => l.t).join("\n"), language);
    const before = side("add"), after = side("del");
    let b = 0, a = 0;
    for (const l of part) {
      const html = l.c === "del" ? before[b++] : after[a++];
      if (!l.c) b++;
      out.push({ c: l.c, html: html || " " });
    }
    from = to;
  }
  return out;
}

function Lines(p: { change: any }) {
  const shown = createMemo(() => painted(p.change));
  return <For each={shown()}>{(l, i) => (l.c === "hunk" ? <Show when={i()}><div class="gap" /></Show> : <div class={l.c} innerHTML={l.html} />)}</For>;
}

function Card(p: { path: string; changes: any[]; open?: boolean }) {
  const kind = () => (p.changes.at(-1).kind?.type === "delete" ? "deleted" : p.changes[0].kind?.type === "add" ? "new" : "");
  return (
    <Fold class="file" start={p.open} head={
      <>
        <span class="path" title={p.path}>{shortPath(p.path)}</span>
        <Show when={kind()}><span class="dim">{kind()}</span></Show>
        <span class="plus">+{tally(p.changes, "add")}</span> <span class="minus">−{tally(p.changes, "del")}</span>
      </>
    }>
      <pre class="diff"><div class="sheet"><For each={p.changes}>{(c, i) => <><Show when={i()}><div class="gap" /></Show><Lines change={c} /></>}</For></div></pre>
    </Fold>
  );
}

export const Diff = (p: { change: any; open?: boolean }) => <Card path={p.change.path} changes={[p.change]} open={p.open} />;

export function Changes() {
  const files = createMemo(() => {
    // Read from the session, not a copy, so the panel keeps up while work continues.
    const items = current()?.items ?? [];
    let from = whole() ? 0 : items.findIndex((i) => i.id === view()?.turn);
    if (from < 0) from = 0;
    const next = whole() ? -1 : items.findIndex((i, n) => n > from && i.type === "userMessage" && !i.content[0]?.text?.startsWith("Tephra's checker found"));
    const map = new Map<string, any[]>();
    for (const i of items.slice(from, next < 0 ? undefined : next))
      if (i.type === "fileChange" && i.status !== "declined")
        for (const c of i.changes) map.set(c.path, [...(map.get(c.path) ?? []), c]);
    return [...map];
  });
  return (
    <SidePanel label="Changes" head={
      <Tabs variant="pill" value={whole() ? "session" : "request"} onChange={(v) => setWhole(v === "session")}>
        <Tabs.List><Tabs.Trigger value="request">This request</Tabs.Trigger><Tabs.Trigger value="session">Whole session</Tabs.Trigger></Tabs.List>
      </Tabs>
    }>
      <div class="files"><For each={files()} fallback={<div class="note">No files changed.</div>}>{([path, changes]) => <Card path={path} changes={changes} open />}</For></div>
    </SidePanel>
  );
}
