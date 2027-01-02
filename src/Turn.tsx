// One request: what was asked, a single line for the work, the answer, what changed and the checker's verdict.
import { createEffect, createMemo, createRoot, createSignal, For, type JSX, Match, onCleanup, Show, Switch, untrack } from "solid-js";
import { Diff, fileName, openChanges, tally } from "./Changes";
import { describe, plainCommand } from "./command";
import { moveWords } from "./folders";
import { onScreen } from "./computer";
import { onOwn } from "./own";
import { UndoButton } from "./Copies";
import { Markdown } from "./Markdown";
import { Button } from "@opencode/ui/button";
import { TextShimmer } from "@opencode/ui/text-shimmer";
import { Job, Wishes } from "./Job";
import { Fold, Tool } from "./parts";
import { settings } from "./settings";
import { ago, Copy, enlarge } from "./chat";
import { FileName } from "./parts";
import { invoke, WEB } from "./bridge";
import { current, edit, fork, isFix, type Item, removeFrom, saidIn, sending } from "./store";

const LOOKS = /^(Get-Content|gc|cat|type|head|tail|Get-ChildItem|gci|ls|dir|rg|grep|findstr|Select-String|git (status|diff|log|show))\b/i;
const HARMLESS = /^(Write-Host|Write-Output|echo|Select-Object|Format-Table|Format-List|Out-String|Measure-Object|Sort-Object|Where-Object|ForEach-Object \{ \$_\.\w+ \}|Get-Location|pwd|cd|wc|sort)\b/i;
type Look = { reads: string[]; other: boolean };

/** Which files a command only looked at, or that it did something else. */
function look(i: Item): Look {
  const actions: any[] = i.commandActions ?? [];
  if (actions.length && actions.every((a) => a.type !== "unknown")) return { reads: actions.map((a) => a.path ?? a.name ?? a.query ?? "files"), other: false };
  const command = plainCommand(i.command);
  const parts = command.split(/\s*(?:;|&&|\|\|?|\n)\s*/).filter(Boolean);
  const looks = parts.filter((x) => LOOKS.test(x));
  if (looks.length && !command.replace(/\d>&1/g, "").includes(">") && parts.every((x) => LOOKS.test(x) || HARMLESS.test(x)))
    return { reads: looks.map((x) => x.match(/[\w./\\-]*\w\.\w+/)?.[0] ?? "files"), other: false };
  return { reads: [], other: true };
}

export function doing(i: Item | undefined): string {
  switch (i?.type) {
    case "commandExecution": {
      const l = look(i);
      if (l.other) return describe(plainCommand(i.command));
      const named = [...new Set(l.reads.filter((r) => r !== "files"))];
      return !named.length ? "Looking through the files" : named.length > 1 ? `Reading ${named.length} files` : `Reading ${fileName(named[0])}`;
    }
    case "fileChange": return i.changes.length === 1 ? `Editing ${fileName(i.changes[0].path)}` : `Editing ${i.changes.length} files`;
    case "agentMessage": return "Writing";
    case "check": return "Checking the work";
    case "webSearch": return "Searching the web";
    case "contextCompaction": return "Making room for more";
    case "mcpToolCall": if (i.server === "computer") return onScreen(i.tool, i.arguments);
      if (i.server === "tephra") return onOwn(i.tool, i.arguments);
    // falls through
    case "dynamicToolCall": return `Using ${i.tool}`;
    default: return "Thinking";
  }
}

const many = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
const clock = (s: number) => (s < 60 ? `${Math.round(s)}s` : `${Math.floor(s / 60)}m ${Math.round(s % 60)}s`);

function Command(p: { item: Item; open?: boolean }) {
  // A whole script is no name for a row. The row then says what it does, and the script stands inside.
  const all = () => plainCommand(p.item.command), long = () => all().length > 300 || all().trim().includes("\n");
  return (
    <Fold class="row" start={p.open} head={
      <>
        <span class={`dot ${p.item.status}`} />
        <Show when={long()} fallback={<code>{all()}</code>}><span class="what">{describe(all())}</span></Show>
        <Show when={p.item.exitCode}><span class="minus">exit {p.item.exitCode}</span></Show>
      </>
    }>
      <Show when={long()}><pre class="output">{all()}</pre></Show>
      <div class="with-copy"><pre class="output">{p.item.aggregatedOutput || "No output"}</pre><Show when={p.item.aggregatedOutput}><Copy text={() => p.item.aggregatedOutput} label="Copy output" /></Show></div>
    </Fold>
  );
}

/** A message in one piece, with its files by their names. */
const added = (i: Item) => { const { words, files } = saidIn(i); return [words, ...files.map((f) => f.name)].filter(Boolean).join(words ? " · " : ", "); };

/** What a thought begins with: its heading or its first sentence. One that goes on for long is no heading. */
const heading = (s: string) => { const one = s.trim().split("\n")[0].replace(/^#+\s*|\*\*|`/g, "").split(/(?<=[.!?])\s/)[0]; return one.length > 200 ? "" : one; };

function Step(p: { item: Item; open?: boolean }) {
  return (
    <Switch>
      <Match when={isFix(p.item)}><div class="note">Sent back by the checker</div></Match>
      <Match when={p.item.type === "userMessage"}><div class="note">You added: {added(p.item)}</div></Match>
      <Match when={p.item.type === "agentMessage" || p.item.type === "plan"}><Markdown text={p.item.text} /></Match>
      <Match when={p.item.type === "reasoning" && p.item.text && !p.item.text.trim().includes("\n") && p.item.text.trim().length <= 200}><div class="note">{p.item.text.trim()}</div></Match>
      <Match when={p.item.type === "reasoning" && p.item.text}>
        <Fold class="thought" start={p.open} head={<span class="what">{heading(p.item.text) || "Thought"}</span>}><div class="text">{p.item.text.trim()}</div></Fold>
      </Match>
      <Match when={p.item.type === "commandExecution"}><Command item={p.item} open={p.open} /></Match>
      <Match when={p.item.type === "fileChange"}><For each={p.item.changes}>{(c) => <Diff change={c} open={p.open} />}</For></Match>
      <Match when={["mcpToolCall", "dynamicToolCall", "webSearch", "contextCompaction"].includes(p.item.type)}><div class="note">{doing(p.item)}</div></Match>
    </Switch>
  );
}

/** Some models write their thoughts like notes, such as "need358" or "A hearts,A clubs". Only spaces are added. Code and names
 * of files stay, and so does a comma that may stand in a large number, such as 6,953. */
export const spaced = (s: string) => s
  .replace(/`[^`]*`|(?<![\w./\\:@#-])([A-Za-z]{3,})(\d+)(?![\w\\@-]|[.:]\w|\/[A-Za-z_])/g, (all, word, number) => (word ? `${word} ${number}` : all))
  .replace(/`[^`]*`|(?<=(\d*)),(?=(\d*))(?=[^\s,"'’”)\]}])/g, (all, before, after) => (all !== "," || (before && before.length <= 3 && after.length === 3) ? all : ", "));

/** The chat for the screen, in as much detail as the chat itself: whole thoughts only where that shows every step. */
export function feedLines(items: Item[], live: boolean, view: string): [string, string][] {
  const last = items.at(-1);
  const short = (s: string) => { const one = s.trim().split("\n")[0].replace(/^#+\s*|\*\*|`/g, "").split(/(?<=[.!?])\s/)[0]; return one.length > 120 ? `${one.slice(0, 119)}…` : one; };
  return items.flatMap((i): [string, string][] => {
    const say = (who: string, words: string): [string, string][] => (words.trim() ? [[who, words.trim().slice(-1500)]] : []);
    if (i.type === "userMessage") return say("user", added(i));
    if (i.type === "agentMessage") return say("said", i.text ?? "");
    const now = live && i === last;
    if (view === "messages" || view === "quiet" || (view === "folded" && !now)) return [];
    if (i.type === "reasoning") return say("did", spaced(view === "everything" ? i.text ?? "" : short(i.text ?? "")));
    return now ? say("did", doing(i)) : [];
  });
}

/** Thoughts that follow each other, as one row: a heading while closed, the words and the time while open. */
function Thought(p: { items: Item[]; open?: boolean }) {
  const [open, setOpen] = createSignal(!!p.open);
  const said = () => p.items.filter((i) => i.text?.trim());
  const last = () => heading(said().at(-1)?.text ?? "");
  const secs = () => p.items.reduce((n, i) => n + (i.startedAtMs && i.completedAtMs ? (i.completedAtMs - i.startedAtMs) / 1000 : 0), 0);
  return (
    <Fold class="thought" open={open()} onOpen={setOpen} head={
      <>
        <span class="name">Thought</span>
        <Show when={!open()}><span class="what faint">{last()}</span></Show>
        <Show when={secs() >= (open() ? 1 : 10)}><span class="faint">{clock(secs())}</span></Show>
      </>
    }>
      <div class="text"><For each={said()}>{(i) => <Markdown text={i.text.trim()} />}</For></div>
    </Fold>
  );
}

const same = (a: Item[], b: Item[]) => a.length === b.length && a.every((x, n) => x === b[n]);

type Row = { id: string; how: string; items: () => Item[]; put: (items: Item[]) => void };
/** Keeps the row of every first step, so an open one stays open, and only a row that got more steps is looked at again. */
function keyed(make: () => { how: string; items: Item[] }[]) {
  return createMemo<Row[]>((old) => {
    const had = new Map(old.map((r) => [r.id, r]));
    return make().map(({ how, items }) => {
      const row = had.get(items[0].id);
      if (row?.how === how) { row.put(items); return row; }
      const [now, put] = createSignal(items, { equals: same });
      return { id: items[0].id, how, items: now, put: (v) => void put(v) };
    });
  }, []);
}

const AT_ONCE = 60;
/** Draws the newest rows at once and the older ones above them bit by bit, so that a long chat opens without a wait. */
function Rows(p: { rows: Row[]; children: (r: Row) => JSX.Element }) {
  const [many, setMany] = createSignal(AT_ONCE);
  createEffect(() => {
    if (p.rows.length <= many()) return;
    const timer = setTimeout(() => setMany((n) => n + AT_ONCE), 16);
    onCleanup(() => clearTimeout(timer));
  });
  // What was drawn stays, also when a new row comes.
  let first = "";
  const shown = createMemo(() => {
    const all = p.rows, at = untrack(() => all.findIndex((r) => r.id === first)), from = Math.max(0, all.length - many());
    const start = at < 0 ? from : Math.min(at, from);
    first = all[start]?.id ?? "";
    return start ? all.slice(start) : all;
  });
  return <For each={shown()}>{p.children}</For>;
}

/** Steps in order, with neighbouring thoughts joined. */
function Steps(p: { items: Item[] }) {
  const rows = keyed(() => {
    const out: { how: string; items: Item[] }[] = [];
    for (const i of p.items) {
      const how = i.type === "reasoning" ? "thought" : "step", last = out.at(-1);
      if (how === "thought" && last?.how === how) last.items.push(i); else out.push({ how, items: [i] });
    }
    return out;
  });
  return <Rows rows={rows()}>{(r) => (r.how === "step" ? <Step item={r.items()[0]} /> : <Thought items={r.items()} />)}</Rows>;
}

/** What a stretch of work came to, such as "read 3 files, ran 2 commands". */
function gist(items: Item[]): string {
  const looks = items.filter((i) => i.type === "commandExecution").map(look);
  const reads = new Set(looks.flatMap((l) => l.reads).filter((r) => r !== "files")).size, ran = looks.filter((l) => l.other).length;
  const acts = items.filter((i) => i.type === "mcpToolCall" && i.server === "computer").reduce((n, i) => n + (i.arguments?.steps?.length ?? 1), 0);
  return [reads && `read ${many(reads, "file")}`, ran && `ran ${many(ran, "command")}`, acts && `used the screen ${many(acts, "time")}`].filter(Boolean).join(", ");
}

/** Which steps a chat view shows on their own, in a group, or not at all. */
function place(i: Item, view: string): "alone" | "group" | "" {
  if (i.type === "userMessage" || view === "everything") return "alone";
  if (view === "messages") return "";
  if (view === "quiet") return i.type === "fileChange" ? "group" : "";
  if (i.type === "agentMessage" || i.type === "plan") return "alone";
  if (view === "detailed" && (i.type === "fileChange" || (i.type === "commandExecution" && look(i).other))) return "alone";
  return "group";
}

function Group(p: { items: Item[] }) {
  const words = () => {
    const edits = new Set(p.items.filter((i) => i.type === "fileChange").flatMap((i) => i.changes.map((c: any) => c.path))).size;
    const s = [edits && `edited ${many(edits, "file")}`, gist(p.items)].filter(Boolean).join(", ") || (p.items.some((i) => i.type === "commandExecution") ? "looked around" : "thought");
    return s[0].toUpperCase() + s.slice(1);
  };
  return (
    <Show when={p.items.some((i) => i.type !== "reasoning")} fallback={<Thought items={p.items} />}>
      <Fold class="thought group" head={<span class="what">{words()}</span>}><div class="steps"><Steps items={p.items} /></div></Fold>
    </Show>
  );
}

function Timeline(p: { items: Item[] }) {
  const rows = keyed(() => {
    const out: { how: string; items: Item[] }[] = [];
    for (const i of p.items) {
      const how = place(i, settings.view), last = out.at(-1);
      if (how === "group" && last?.how === how) last.items.push(i); else if (how) out.push({ how, items: [i] });
    }
    return out;
  });
  return <Rows rows={rows()}>{(r) => (r.how === "alone" ? <Step item={r.items()[0]} open /> : <Group items={r.items()} />)}</Rows>;
}

const VERDICTS: Record<string, string> = {
  completed: "Checked", incomplete: "Not finished", stopped: "Check stopped", failed: "Not checked",
};

function Badge(p: { checks: Item[] }) {
  const last = () => p.checks.at(-1)!;
  return (
    <Fold class={`badge ${last().status}`} head={<><span class={`dot ${last().status}`} />{VERDICTS[last().status]}{p.checks.length > 1 ? ` after ${p.checks.length} rounds` : ""}</>}>
      <For each={p.checks}>{(c) => (
        <div class="verdict">
          <Show when={c.checked} fallback="The checker gave no verdict.">{c.checked}</Show>
          <Show when={c.missing?.length}><ul><For each={c.missing}>{(m: string) => <li>{m}</li>}</For></ul></Show>
        </div>
      )}</For>
    </Fold>
  );
}

const LONG = 600;
/** A long request shows its first lines, so the work under it stays in view. */
function Asked(p: { text: string }) {
  const [all, setAll] = createSignal(false);
  const long = () => p.text.length > LONG || p.text.split("\n").length > 8;
  return (
    <>
      <div classList={{ clipped: long() && !all() }}>{p.text}</div>
      <Show when={long()}><Button class="more" size="small" variant="ghost-muted" flush="start" aria-expanded={all()} onClick={() => setAll(!all())}>{all() ? "Show less" : "Show all"}</Button></Show>
    </>
  );
}

/** Where each request of the open chat starts and ends. Ids are plain strings, so a finished one is never redrawn. */
export const turns = createRoot(() => createMemo(() => {
  const out = new Map<string, [number, number]>(), all = current()?.items ?? [];
  let last: [number, number] | undefined;
  all.forEach((i, n) => {
    if (n && (i.type !== "userMessage" || isFix(i))) return;
    if (last) last[1] = n;
    out.set(i.id, (last = [n, all.length]));
  });
  return out;
}));

export function Turn(p: { id: string; last: boolean }) {
  const [open, setOpen] = createSignal(false), [sure, setSure] = createSignal(false);
  const [now, setNow] = createSignal(Date.now());
  // A step that is added belongs to the last turn. The ones before it stay as they are.
  const items = createMemo(() => {
    const span = turns().get(p.id);
    return span ? current()!.items.slice(...span).filter((i) => i.type !== "moved") : [];
  }, [], { equals: same });
  /** Folders that got another name come from Tephra and are no part of the work. */
  const moves = createMemo(() => { const span = turns().get(p.id); return span ? current()!.items.slice(...span).filter((i) => i.type === "moved") : []; }, [], { equals: same });
  const prompt = () => (items()[0]?.type === "userMessage" ? items()[0] : undefined);
  const said = createMemo(() => (prompt() ? saidIn(prompt()!) : { words: "", files: [] }));
  const turnId = () => items().findLast((i) => i.turnId)?.turnId as string | undefined;
  const stopped = () => !!items().at(-1)?.stopped;
  /** Codex can go back only to the start of a turn, and a message added while it worked is in the middle of one. */
  const first = () => !!prompt()?.turnId && (current()?.items ?? []).find((i) => i.turnId === prompt()!.turnId)?.id === prompt()!.id;
  const sent = () => prompt()?.startedAtMs || prompt()?.at || 0;
  const rest = createMemo(() => items().slice(prompt() ? 1 : 0));
  const live = () => p.last && !!(current()?.turn || current()?.checking);
  const checks = createMemo(() => rest().filter((i) => i.type === "check" && i.status !== "inProgress"));
  const answer = createMemo(() => {
    const steps = rest().filter((i) => i.type !== "check");
    const found = steps.findLast((i) => i.type === "agentMessage");
    // While working, a message followed by more work was only a remark along the way.
    return !live() || steps.at(-1) === found ? found : undefined;
  });
  const work = createMemo(() => rest().filter((i) => i !== answer() && i.type !== "check" && !(i.type === "reasoning" && !i.text)));
  const each = keyed(() => (settings.view === "folded" ? work() : []).map((i) => ({ how: "step", items: [i] })));
  const changes = createMemo(() => rest().filter((i) => i.type === "fileChange" && i.status !== "declined").flatMap((i) => i.changes));
  const files = createMemo(() => new Set(changes().map((c: any) => c.path)).size);
  /** When each piece of work began and ended. Compacting later is one of its own, and the days before it are not work. */
  const spans = createMemo(() => {
    const out = new Map<string, [number, number]>();
    // The message itself is the start, so what the model reads before its first word counts too.
    for (const i of items()) {
      if (!i.turnId || !i.startedAtMs) continue;
      const span = out.get(i.turnId);
      if (!span) out.set(i.turnId, [i.startedAtMs, i.completedAtMs ?? 0]);
      else span[1] = Math.max(span[1], i.completedAtMs ?? 0);
    }
    return out;
  });
  const took = () => {
    if (live()) { const turn = current()?.turn, from = (turn ? spans().get(turn) : [...spans().values()].at(-1))?.[0] ?? (turn ? current()?.began : undefined); return from ? (now() - from) / 1000 : 0; }
    return [...spans().values()].reduce((n, [from, to]) => n + Math.max(0, to - from), 0) / 1000;
  };
  /** The time of day the work ended, with the day if that was not today. */
  const ended = () => {
    const at = live() ? 0 : Math.max(0, ...[...spans().values()].map((s) => s[1]));
    if (!at) return "";
    const day = new Date(at), today = day.toDateString() === new Date(now()).toDateString();
    return `${stopped() ? "stopped" : "finished"} ${today ? "" : `${day.toLocaleDateString(undefined, { month: "short", day: "numeric" })}, `}${day.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}`;
  };
  const summary = () => [took() ? `Worked for ${took() < 1 ? "under 1s" : clock(took())}` : "Worked", gist(work()), ended()].filter(Boolean).join(", ");
  const folded = () => settings.view === "folded";
  // Steps opened to watch the work fold away once it is finished; opening them afterwards keeps them open.
  createEffect((was) => {
    if (was && !live()) setOpen(false);
    return live();
  }, false);
  createEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), live() ? 1000 : 60_000);
    onCleanup(() => clearInterval(timer));
  });
  const Now = () => (
    <>
      <TextShimmer class="what" text={live() ? doing(rest().at(-1)) : summary()} active={live()} />
      <Show when={live() && took() >= 1}><span class="dim">{clock(took())}</span></Show>
    </>
  );
  return (
    <section class="turn">
      <Show when={prompt()}>
        <div class="user">
          <For each={prompt()!.content.filter((c: any) => c.type === "image" && c.url?.startsWith("data:"))}>{(c: any) => <button class="shown" onClick={() => enlarge(c.url)} aria-label="Enlarge image"><img src={c.url} alt="Attached image" /></button>}</For>
          <Show when={said().files.length}>
            <div class="attached">
              <For each={said().files}>{(f) => {
                const folder = f.path?.match(/^(.+)[\\/]/)?.[1];
                return (
                  <button disabled={WEB || !folder} title={`${f.name}${folder ? `\n${f.path}${WEB ? "" : "\nClick to open the folder it is in"}` : ""}`} onClick={() => invoke("explore", { folder }).catch((e) => console.warn(e))}>
                    <FileName name={f.name} about={f.about} />
                  </button>
                );
              }}</For>
            </div>
          </Show>
          <Show when={said().words}><Asked text={said().words} /></Show>
        </div>
        <div class="acts mine">
          <Show when={prompt()!.local || prompt()!.failed}><span class="sending" classList={{ minus: !!prompt()!.failed }}>{prompt()!.failed ? "Not sent" : "Sending…"}</span></Show>
          <Show when={sent()}><time title={new Date(sent()).toLocaleString()}>{ago(sent(), now())}</time></Show>
          <Copy text={() => said().words || said().files.map((f) => f.name).join("\n")} label="Copy message" />
          <Show when={first() && !current()?.turn && !sending()}>
            <Tool icon="edit" label="Edit message" title="Edit: goes back to before this message. Files stay as they are" onClick={() => edit(current()!.id, prompt()!)} />
            <Show when={sure()} fallback={<Tool icon="outline-trash" label="Delete message" title="Delete this message and everything after it. Files stay as they are" onClick={() => setSure(true)} />}>
              <span class="sure">
                <Button size="small" variant="danger" onClick={() => { setSure(false); removeFrom(current()!.id, prompt()!); }}>Delete from here</Button>
                <Button size="small" onClick={() => setSure(false)}>Cancel</Button>
              </span>
            </Show>
          </Show>
        </div>
      </Show>
      <Show when={!folded()}><Timeline items={work()} /></Show>
      <Show when={folded() && (live() || work().length)}>
        <Fold class={live() ? "status live" : "status"} open={open()} onOpen={setOpen} head={<Now />}>
          <div class="steps"><Rows rows={each()}>{(r) => <Step item={r.items()[0]} />}</Rows></div>
        </Fold>
      </Show>
      <Show when={answer()}><Markdown text={answer()!.text} /></Show>
      <Show when={!live() && (answer() || stopped())}>
        <div class="acts">
          <Show when={answer()}><Copy text={() => answer()!.text} label="Copy response" /></Show>
          <Show when={turnId()}><Tool icon="fork" label="Fork from here" title="Fork: a new chat with everything up to here" onClick={() => fork(current()!.id, turnId())} /></Show>
          <Show when={stopped()}><span>Interrupted</span></Show>
        </div>
      </Show>
      <Show when={!folded() && (live() || (work().length && settings.view !== "messages"))}>
        <div class="status flat" classList={{ live: live() }}><Now /></div>
      </Show>
      <Show when={files() || (checks().length && !live())}>
        <div class="outcome">
          <Show when={files()}>
            <Button class="changed" onClick={() => openChanges(p.id, changes())}>
              {many(files(), "file")} changed <span class="plus">+{tally(changes(), "add")}</span> <span class="minus">−{tally(changes(), "del")}</span>
            </Button>
          </Show>
          <Show when={checks().length && !live()}><Badge checks={checks()} /></Show>
        </div>
      </Show>
      <Show when={p.last}><Job live={live()} /><Wishes live={live()} /></Show>
      <Show when={!live()}><UndoButton turns={[...spans().keys()]} /></Show>
      <For each={moves()}>{(m) => <div class="moved" title={`${m.from}\n${m.to}`}>{moveWords(m.from, m.to)}</div>}</For>
    </section>
  );
}
