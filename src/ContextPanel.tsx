// What a session's context is made of, how it grew, and what every request cost. Modeled on dsh-context's design.
import { Button } from "@opencode/ui/button";
import { Fold, SidePanel } from "./parts";
import { invoke } from "./bridge";
import { createEffect, createMemo, createResource, createSignal, For, on, onCleanup, Show } from "solid-js";
import { fileName, shortPath, tally } from "./Changes";
import { describe, plainCommand } from "./command";
import { whole } from "./panel";
import { PanelTabs } from "./PanelTabs";
import { compactLimit, most } from "./settings";
import { current, currentModel, exportSession, pastRequest, pollSpeed, state } from "./store";

type Part = { line: number; sub: number | null; kind: number; tokens: number; title: string; from: number; until: number | null };
type Req = { time: string; input: number; cached: number; output: number; reasoning: number; mix: number[]; model_s: number; command_s: number; compacted: boolean };
type Log = { requests: Req[]; parts: Part[] };

const KINDS = ["System prompt", "Tools", "Added context", "Your messages", "Replies and commands", "Thinking", "Command results"];
const n = (x: number) => Math.round(x).toLocaleString("en-US");
export const short = (x: number) => (x < 1000 ? `${Math.round(x)}` : x < 1e6 ? `${(x / 1000).toFixed(x < 10_000 ? 1 : 0)}k` : `${(x / 1e6).toFixed(x < 1e7 ? 2 : 1)}M`);
const pct = (a: number, b: number) => (!b ? "–" : a < b && a / b > 0.995 ? `${(Math.floor((a / b) * 1000) / 10).toFixed(1)}%` : `${((a / b) * 100).toFixed(0)}%`);
const span = (s: number) => (s < 1 ? `${Math.round(s * 1000)} ms` : s < 60 ? `${s.toFixed(1)}s` : `${Math.floor(s / 60)}m ${Math.round(s % 60)}s`);
const sum = <T,>(list: T[], f: (x: T) => number) => list.reduce((a, x) => a + f(x), 0);

const Tile = (p: { name: string; value: string; hint?: string }) => <div class="tile" title={p.hint}><b>{p.value}</b><span>{p.name}</span></div>;

function PartRow(p: { part: Part; tokens: number }) {
  const [open, setOpen] = createSignal(false);
  const [text] = createResource(() => open() && current()?.id, (id) => invoke<string>("session_part", { id, line: p.part.line, sub: p.part.sub }).catch(String));
  return (
    <Fold class="part" onOpen={setOpen} head={<><span class="path" title={p.part.title}>{p.part.title || "Empty"}</span><span class="dim">{short(p.tokens)}</span></>}>
      <pre class="output">{text() ?? "Reading…"}</pre>
    </Fold>
  );
}

const STEP = 60;
function Kind(p: { kind: number; tokens: number; parts: Part[]; total: number }) {
  const [shown, setShown] = createSignal(STEP);
  const scale = () => { const raw = sum(p.parts, (x) => x.tokens); return raw ? p.tokens / raw : 0; };
  return (
    <Fold class="kind" head={<><i style={{ background: `var(--k${p.kind})` }} /><span class="grow">{KINDS[p.kind]}</span><span class="dim">{pct(p.tokens, p.total)}</span><b>{short(p.tokens)}</b></>}>
      <Show when={p.kind !== 1} fallback={<p class="note">Codex leaves the tool descriptions out of its log, so this is what remains of the total.</p>}>
        <For each={p.parts.slice(0, shown())} fallback={<p class="note">Nothing here.</p>}>{(x) => <PartRow part={x} tokens={x.tokens * scale()} />}</For>
        <Show when={p.parts.length > shown()}><button class="more" onClick={() => setShown(shown() + STEP)}>Show {Math.min(STEP, p.parts.length - shown())} more</button></Show>
      </Show>
    </Fold>
  );
}

const BARS = 90;
/** Parts that did not change stay the same objects, so their rows are not drawn anew and stay open. */
function keepParts(old: Log | null, now: Log): Log {
  const had = new Map(old?.parts.map((p) => [`${p.line}/${p.sub}`, p]));
  return { ...now, parts: now.parts.map((p) => { const o = had.get(`${p.line}/${p.sub}`); return o && o.until === p.until && o.from === p.from ? o : p; }) };
}
function Session() {
  const [log, setLog] = createSignal<Log | null>(null);
  const [wrong, setWrong] = createSignal("");
  const [over, setOver] = createSignal<number | null>(null);
  const [picked, setPicked] = createSignal<number | null>(null);
  const id = () => state.active;
  // Read again after each request, but never more than once every two seconds.
  let timer = 0, last = 0;
  const load = () => {
    clearTimeout(timer);
    timer = window.setTimeout(async () => {
      last = Date.now();
      const mine = id();
      if (!mine) return;
      try {
        const got = await invoke<Log>("session_context", { id: mine });
        // Basalt's own figures for the newest request come along, or its tiles would fill in a moment later.
        await pollSpeed();
        if (mine === id()) { setLog((old) => keepParts(old, got)); setWrong(""); }
      } catch (e) { if (mine === id()) setWrong(String(e)); }
    }, Math.max(0, last + 2000 - Date.now()));
  };
  createEffect(on(id, () => { setLog(null); setWrong(""); setPicked(null); last = 0; load(); }));
  createEffect(on(() => [current()?.tokens, current()?.turn], load, { defer: true }));
  onCleanup(() => clearTimeout(timer));

  const requests = () => log()?.requests ?? [];
  const at = () => over() ?? picked() ?? requests().length - 1;
  const chosen = () => requests()[at()];
  const base = () => requests()[Math.min(picked() ?? Infinity, requests().length - 1)];
  const context = () => currentModel()?.context_length ?? 0;
  const limit = () => compactLimit(context()) ?? most(context());
  // Long sessions share bars: each shows the last request of its stretch.
  const bars = createMemo(() => {
    const count = requests().length, every = Math.max(1, Math.ceil(count / BARS)), out: number[] = [];
    for (let i = 0; i < count; i += every) out.push(Math.min(count - 1, i + every - 1));
    return out;
  });
  const every = () => Math.max(1, Math.ceil(requests().length / BARS));
  const squeezed = (i: number) => requests().slice(Math.max(0, i - every() + 1), i + 1).some((r) => r.compacted);
  const top = createMemo(() => Math.max(1, ...requests().map((r) => r.input)) * 1.05);
  const fill = (r: Req) => {
    let from = 0;
    return `linear-gradient(to top, ${r.mix.map((m, k) => { const a = from; from += (m / r.input) * 100; return `var(--k${k}) ${a}% ${from}%`; }).join(", ")})`;
  };
  const live = createMemo(() => {
    const i = Math.min(picked() ?? Infinity, requests().length - 1);
    return (log()?.parts ?? []).filter((p) => p.from <= i && (p.until === null || p.until > i)).reverse();
  });
  const work = createMemo(() => ({ model: sum(requests(), (r) => r.model_s), command: sum(requests(), (r) => r.command_s) }));
  const items = () => current()?.items ?? [];
  const edited = createMemo(() => {
    const map = new Map<string, any[]>();
    for (const i of items()) if (i.type === "fileChange" && i.status !== "declined") for (const c of i.changes) map.set(c.path, [...(map.get(c.path) ?? []), c]);
    return [...map];
  });
  const commands = createMemo(() => items().filter((i) => i.type === "commandExecution").reverse());
  const [many, setMany] = createSignal(20);

  return (
    <Show when={id()} fallback={<p class="note">Open a chat to see what it is made of.</p>}>
      <Show when={base()} fallback={<p class="note">{wrong() || (log() ? "No requests yet." : "Reading the chat…")}</p>}>
        <section>
          <h3>In the context <span>{n(base()!.input)} tokens, {pct(base()!.input, context())} of {n(context())}</span></h3>
          <div class="stack" role="img" aria-label="Context by kind">
            <For each={KINDS}>{(name, k) => <Show when={base()!.mix[k()] / context() > 0.002}><div title={`${name}: ${n(base()!.mix[k()])}`} style={{ width: `${(base()!.mix[k()] / context()) * 100}%`, background: `var(--k${k()})` }} /></Show>}</For>
            <span class="limit" style={{ left: `${(limit() / context()) * 100}%` }} title={`Compacts at ${n(limit())}`} />
          </div>
          <div class="dim ends"><span>The split is an estimate; the total is exact.</span><span>Compacts at {short(limit())}</span></div>
          <Show when={picked() !== null}><p class="note">Showing request {picked()! + 1}. <button class="more inline" onClick={() => setPicked(null)}>Back to now</button></p></Show>
          <For each={KINDS}>{(_, k) => <Kind kind={k()} tokens={base()!.mix[k()]} total={base()!.input} parts={live().filter((p) => p.kind === k())} />}</For>
        </section>
        <section>
          <h3>Requests <span>{n(requests().length)}{every() > 1 ? `, ${every()} per bar` : ""}</span></h3>
          <div class="bars" onPointerLeave={() => setOver(null)}>
            <For each={bars()}>{(i) => (
              <button aria-label={`Request ${i + 1}, ${n(requests()[i]?.input ?? 0)} tokens`} classList={{ on: picked() === i, cut: squeezed(i) }}
                onPointerEnter={() => setOver(i)} onFocus={() => setOver(i)} onBlur={() => setOver(null)} onClick={() => setPicked(picked() === i ? null : i)}>
                <Show when={requests()[i]}>{(r) => <div style={{ height: `${(r().input / top()) * 100}%`, background: fill(r()) }} />}</Show>
              </button>
            )}</For>
          </div>
          <Show when={chosen()}>{(r) => {
            const past = () => pastRequest(r().input, r().output);
            return (
              <div class="readout">
                <div><b>Request {at() + 1}</b> at {new Date(r().time).toLocaleTimeString()}{r().compacted ? ", after compacting" : ""}</div>
                <div class="tiles">
                  <Tile name="read" value={short(r().input)} hint={n(r().input)} />
                  <Tile name="reused" value={pct(r().cached, r().input)} hint={`${n(r().cached)} tokens`} />
                  <Tile name="new" value={short(r().input - r().cached)} hint={n(r().input - r().cached)} />
                  <Tile name="written" value={short(r().output)} hint={`${n(r().reasoning)} of them thinking`} />
                  <Tile name="model time" value={span(r().model_s)} />
                  <Tile name="prefill" value={past() ? span(past()!.prompt_ms / 1000) : "–"} />
                  <Tile name="tok/s" value={past()?.decode_tok_s?.toFixed(0) ?? "–"} />
                </div>
              </div>
            );
          }}</Show>
        </section>
        <section>
          <h3>Totals</h3>
          <div class="tiles">
            <Tile name="read" value={short(sum(requests(), (r) => r.input))} />
            <Tile name="reused" value={pct(sum(requests(), (r) => r.cached), sum(requests(), (r) => r.input))} />
            <Tile name="new" value={short(sum(requests(), (r) => r.input - r.cached))} />
            <Tile name="written" value={short(sum(requests(), (r) => r.output))} />
            <Tile name="thinking" value={short(sum(requests(), (r) => r.reasoning))} />
            <Show when={current()?.checkTokens}><Tile name="checker" value={short(current()!.checkTokens)} hint="Tokens the checker used since Tephra opened" /></Show>
          </div>
          <Show when={work().model + work().command > 0}>
            <div class="stack thin" role="img" aria-label="Time by kind">
              <div style={{ width: `${(work().model / (work().model + work().command)) * 100}%`, background: "var(--k0)" }} />
              <div style={{ width: `${(work().command / (work().model + work().command)) * 100}%`, background: "var(--k1)" }} />
            </div>
            <div class="legend"><span><i style={{ background: "var(--k0)" }} />Model {span(work().model)}</span><span><i style={{ background: "var(--k1)" }} />Commands {span(work().command)}</span></div>
          </Show>
        </section>
        <section>
          <h3>Files changed <span>{edited().length}</span></h3>
          <For each={edited()}>{([path, changes]) => <div class="line"><span class="path" title={path}>{shortPath(path)}</span><span class="plus">+{tally(changes, "add")}</span><span class="minus">−{tally(changes, "del")}</span></div>}</For>
        </section>
        <section>
          <h3>Commands <span>{commands().length}</span></h3>
          <For each={commands().slice(0, many())}>{(c) => (
            <Fold class="part" head={<><span class={`dot ${c.status}`} /><span class="path" title={plainCommand(c.command)}>{describe(plainCommand(c.command))}</span><Show when={c.exitCode}><span class="minus">exit {c.exitCode}</span></Show><span class="dim">{c.durationMs != null ? span(c.durationMs / 1000) : ""}</span></>}>
              <pre class="output">{plainCommand(c.command)}{"\n\n"}{c.aggregatedOutput || "No output"}</pre>
            </Fold>
          )}</For>
          <Show when={commands().length > many()}><button class="more" onClick={() => setMany(many() + 50)}>Show more</button></Show>
        </section>
        <div class="buttons"><Button onClick={() => exportSession(id()!)}>Export chat</Button></div>
      </Show>
    </Show>
  );
}

const DAYS = 14;
function Everything() {
  const [all] = createResource(() => invoke<{ sessions: number; hours: Record<string, number[]> }>("all_sessions"));
  const [over, setOver] = createSignal<number | null>(null);
  /** The day that was clicked, which stays until another one is or it is clicked again. */
  const [chosen, setChosen] = createSignal("");
  const days = createMemo(() => {
    const map = new Map<string, number[]>();
    for (const [hour, v] of Object.entries(all()?.hours ?? {})) {
      const key = new Date(`${hour}:00:00Z`).toDateString(), have = map.get(key) ?? [0, 0, 0, 0];
      map.set(key, have.map((x, i) => x + v[i]));
    }
    return Array.from({ length: DAYS }, (_, i) => {
      const d = new Date(); d.setDate(d.getDate() - (DAYS - 1 - i));
      return { day: d, v: map.get(d.toDateString()) ?? [0, 0, 0, 0] };
    });
  });
  const total = (i: number) => sum(Object.values(all()?.hours ?? {}), (v) => v[i]);
  const top = createMemo(() => Math.max(1, ...days().map((d) => d.v[0] + d.v[2])));
  const place = () => days().findIndex((d) => d.day.toDateString() === chosen());
  const shown = () => days()[over() ?? (place() < 0 ? DAYS - 1 : place())];
  return (
    <Show when={all()} fallback={<p class="note">{all.error ? String(all.error) : "Reading every chat…"}</p>}>
      <section>
        <h3>All time</h3>
        <div class="tiles">
          <Tile name="chats" value={n(all()!.sessions)} /><Tile name="requests" value={short(total(3))} /><Tile name="read" value={short(total(0))} />
          <Tile name="reused" value={pct(total(1), total(0))} /><Tile name="written" value={short(total(2))} />
        </div>
      </section>
      <section>
        <h3>Tokens per day <span>last {DAYS} days</span></h3>
        <div class="bars days" onPointerLeave={() => setOver(null)}>
          <For each={days()}>{(d, i) => (
            <button aria-label={`${d.day.toDateString()}, ${n(d.v[0] + d.v[2])} tokens`} aria-pressed={place() === i()} classList={{ on: place() === i() }}
              onPointerEnter={() => setOver(i())} onFocus={() => setOver(i())} onBlur={() => setOver(null)}
              onClick={() => { setOver(null); setChosen(place() === i() ? "" : d.day.toDateString()); }}>
              <div style={{ height: `${((d.v[0] + d.v[2]) / top()) * 100}%`, background: "var(--k0)" }} />
            </button>
          )}</For>
        </div>
        <div class="readout"><b>{shown().day.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric" })}</b>: {short(shown().v[0])} read, {pct(shown().v[1], shown().v[0])} reused, {short(shown().v[2])} written in {n(shown().v[3])} requests</div>
      </section>
    </Show>
  );
}

function Now() {
  const r = () => state.basalt.requests[0], g = () => state.basalt.gpu;
  return (
    <section>
      <h3>Latest request in Basalt</h3>
      <Show when={r()} fallback={<p class="note">Nothing yet.</p>}>
        <div class="tiles">
          <Tile name="reused" value={pct(r()!.reused, r()!.prompt_tokens)} hint={`${n(r()!.reused)} of ${n(r()!.prompt_tokens)} tokens`} />
          <Tile name="new" value={short(r()!.prompt_tokens - r()!.reused)} />
          <Tile name="prefill" value={span(r()!.prompt_ms / 1000)} />
          <Tile name="prefill tok/s" value={short(prefill(r()!))} />
          <Tile name="first token" value={r()!.ttft_s != null ? span(r()!.ttft_s!) : "–"} />
          <Tile name="tok/s" value={r()!.decode_tok_s?.toFixed(0) ?? "–"} />
          <Show when={state.basalt.requests.some((x) => x.drafts_offered)}><Tile name="drafts taken" value={pct(r()!.drafts_accepted ?? 0, r()!.drafts_offered ?? 0)} hint={`${n(r()!.drafts_accepted ?? 0)} of ${n(r()!.drafts_offered ?? 0)}`} /></Show>
        </div>
      </Show>
      <Show when={r() || state.reading}><div class="dim">{state.reading ? `Reading the prompt: ${n(state.reading.done ?? 0)} of ${n(state.reading.total)} tokens` : `Prompt: ${n(r()!.prompt_tokens)} tokens, all read`}</div></Show>
      <Show when={g()}><div class="dim">GPU: {(g().mem_used / 2 ** 30).toFixed(1)} of {(g().mem_total / 2 ** 30).toFixed(0)} GB, {g().temp}°C, {g().power?.toFixed(0)} W</div></Show>
    </section>
  );
}
export const prefill = (r: { prompt_tokens: number; reused: number; prompt_ms: number }) => (r.prompt_ms ? ((r.prompt_tokens - r.reused) / r.prompt_ms) * 1000 : 0);

export function ContextPanel() {
  return (
    <SidePanel label="Context" head={<PanelTabs />}>
      <div class="files context"><Now /><Show when={whole()} fallback={<Session />}><Everything /></Show></div>
    </SidePanel>
  );
}
