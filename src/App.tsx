import { createEffect, createMemo, createSignal, For, on, onCleanup, onMount, Show } from "solid-js";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Changes, closeChanges } from "./Changes";
import { Find, Viewer } from "./chat";
import { copyCode } from "./code";
import { plainCommand } from "./command";
import { onScreen } from "./computer";
import { ContextPanel } from "./ContextPanel";
import { onNotificationClick } from "./notify";
import { panel, setPanel } from "./panel";
import { settings } from "./settings";
import { SettingsPanel } from "./SettingsPanel";
import { Turn } from "./Turn";
import { lookForUpdate } from "./update";
import { Preview } from "./Preview";
import { Button } from "@opencode/ui/button";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { Composer } from "./Composer";
import { Sidebar, Start } from "./Sidebar";
import { TitleBar } from "./TitleBar";
import { type Approval, connect, current, decide, followModel, isFix, newSession, open, pollReading, pollSpeed, sentCount, state } from "./store";

function Ask(p: { a: Approval }) {
  return (
    <div class="ask">
      <div>{p.a.kind === "command" ? "Run this command?" : p.a.kind === "computer" ? "Do this on your screen?" : "Apply this change?"}</div>
      <Show when={p.a.kind === "computer"}><pre>{onScreen(p.a.tool!, p.a.args)}</pre></Show>
      <Show when={p.a.command}><pre>{plainCommand(p.a.command!)}</pre></Show>
      <Show when={p.a.reason}><div class="dim">{p.a.reason}</div></Show>
      <div class="buttons">
        <Button variant="contrast" onClick={() => decide(p.a, "accept")}>Approve</Button>
        <Button onClick={() => decide(p.a, "acceptForSession")}>Approve for this session</Button>
        <Button onClick={() => decide(p.a, "decline")}>Deny</Button>
      </div>
    </div>
  );
}

export function App() {
  let scroller!: HTMLDivElement;
  let content!: HTMLDivElement;
  let pinned = true, lastTop = 0;
  const [far, setFar] = createSignal(false), [finding, setFinding] = createSignal(false);
  const howFar = () => {
    const below = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
    setFar(below > Math.max(400, scroller.clientHeight));
    return below;
  };
  const scrolled = () => {
    const below = howFar();
    // Only the reader going up stops the following. New text arriving also moves the end away, and that must not.
    if (below < 60) pinned = true;
    else if (scroller.scrollTop < lastTop - 2) pinned = false;
    lastTop = scroller.scrollTop;
  };
  const latest = () => scroller.scrollTo({ top: scroller.scrollHeight, behavior: "smooth" });
  /** To the message above or below the one at the top of the view. Past the last one is the end. */
  const jump = (step: number) => {
    const top = scroller.getBoundingClientRect().top;
    const tops = [...scroller.querySelectorAll(".turn")].map((t) => t.getBoundingClientRect().top - top - 12);
    const to = step < 0 ? tops.findLast((y) => y < -4) : tops.find((y) => y > 4);
    if (to === undefined) { if (step > 0) latest(); return; }
    pinned = false;
    scroller.scrollBy({ top: to });
  };
  // One entry per request. Ids are plain strings, so a finished turn is never redrawn while the next one streams.
  const turns = createMemo(() => (current()?.items ?? []).filter((i, n) => n === 0 || (i.type === "userMessage" && !isFix(i))).map((i) => i.id));
  const approvals = () => state.approvals.filter((a) => a.threadId === state.active);

  onMount(() => {
    connect();
    const timer = setInterval(pollSpeed, 1000), fast = setInterval(pollReading, 200);
    onCleanup(() => clearInterval(fast));
    const follow = setInterval(followModel, 3000);
    lookForUpdate();
    const updates = setInterval(lookForUpdate, 6 * 3600_000);
    // Follow new output only while the reader is at the bottom.
    const watch = new ResizeObserver(() => { if (pinned) scroller.scrollTo(0, scroller.scrollHeight); howFar(); });
    watch.observe(content);
    watch.observe(scroller);
    const keys = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") { e.preventDefault(); newSession(); }
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "e") { e.preventDefault(); if (!e.repeat) invoke("explore", { folder: current()?.cwd ?? state.folder }).catch(() => {}); }
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") { e.preventDefault(); if (state.active) { setFinding(true); document.querySelector<HTMLInputElement>(".find-bar input")?.select(); } }
      if (e.altKey && !e.ctrlKey && !e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); jump(e.key === "ArrowUp" ? -1 : 1); }
      if ((e.ctrlKey || e.metaKey) && e.key === ",") { e.preventDefault(); setPanel(panel() === "settings" ? "" : "settings"); }
    };
    addEventListener("keydown", keys);
    addEventListener("click", copyCode);
    const clicks = onNotificationClick((id) => state.sessions[id] && open(id));
    onCleanup(() => { clearInterval(timer); clearInterval(follow); clearInterval(updates); watch.disconnect(); removeEventListener("keydown", keys); removeEventListener("click", copyCode); clicks.then((off) => off()); });
  });
  createEffect(on(() => state.active, () => { pinned = true; lastTop = 0; setFar(false); setFinding(false); closeChanges(); }));
  createEffect(on(sentCount, () => { pinned = true; requestAnimationFrame(() => scroller.scrollTo(0, scroller.scrollHeight)); }, { defer: true }));
  createEffect(() => { getCurrentWebview().setZoom(settings.zoom / 100).catch(() => {}); });

  return (
    <div class="app" classList={{ split: !!panel() }} style={{ "--light": `${settings.brightness / 100}`, "--side": settings.sidebar ? `${settings.sidebar}px` : "initial", "--panel": settings.panel ? `${settings.panel}px` : "initial" }}>
      <TitleBar />
      <Sidebar />
      <Viewer />
      <main classList={{ start: !state.active }}>
        <div class="scroll" ref={scroller} onScroll={scrolled}>
          <div class="content" ref={content}>
            <Show when={current()} fallback={
              <Start />
            }>
              <For each={turns()}>{(id, i) => <Turn id={id} last={i() === turns().length - 1} />}</For>
              <For each={approvals()}>{(a) => <Ask a={a} />}</For>
              <Show when={current()!.error}><div class="error">{current()!.error}</div></Show>
            </Show>
            <Show when={state.active && state.phase !== "ready"}><div class="error">{state.message}</div></Show>
          </div>
        </div>
        <Show when={finding()}><Find in={() => content} close={() => { setFinding(false); document.querySelector<HTMLElement>(".composer textarea")?.focus(); }} /></Show>
        <div class="latest"><Show when={far() && state.active}><IconButton size="large" variant="neutral" icon={<Icon name="arrow-up" />} onClick={latest} aria-label="Jump to latest" title="Jump to latest" /></Show></div>
        <Composer />
      </main>
      <Show when={state.active && panel() === "changes"}><Changes /></Show>
      <Show when={panel() === "preview"}><Preview /></Show>
      <Show when={panel() === "context"}><ContextPanel /></Show>
      <Show when={panel() === "settings"}><SettingsPanel /></Show>
    </div>
  );
}
