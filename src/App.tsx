import { createEffect, createMemo, For, on, onCleanup, onMount, Show } from "solid-js";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Changes, closeChanges } from "./Changes";
import { copyCode } from "./code";
import { plainCommand } from "./command";
import { ContextPanel } from "./ContextPanel";
import { onNotificationClick } from "./notify";
import { panel, setPanel } from "./panel";
import { settings } from "./settings";
import { SettingsPanel } from "./SettingsPanel";
import { Turn } from "./Turn";
import { lookForUpdate } from "./update";
import { Preview } from "./Preview";
import { Button } from "@opencode/ui/button";
import { Composer } from "./Composer";
import { Sidebar, Start } from "./Sidebar";
import { TitleBar } from "./TitleBar";
import { type Approval, connect, current, decide, followModel, isFix, newSession, open, pollReading, pollSpeed, state } from "./store";

function Ask(p: { a: Approval }) {
  return (
    <div class="ask">
      <div>{p.a.kind === "command" ? "Run this command?" : "Apply this change?"}</div>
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
  let pinned = true;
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
    const watch = new ResizeObserver(() => pinned && scroller.scrollTo(0, scroller.scrollHeight));
    watch.observe(content);
    const keys = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") { e.preventDefault(); newSession(); }
      if ((e.ctrlKey || e.metaKey) && e.key === ",") { e.preventDefault(); setPanel(panel() === "settings" ? "" : "settings"); }
    };
    addEventListener("keydown", keys);
    addEventListener("click", copyCode);
    const clicks = onNotificationClick((id) => state.sessions[id] && open(id));
    onCleanup(() => { clearInterval(timer); clearInterval(follow); clearInterval(updates); watch.disconnect(); removeEventListener("keydown", keys); removeEventListener("click", copyCode); clicks.then((off) => off()); });
  });
  createEffect(on(() => state.active, () => { pinned = true; closeChanges(); }));
  createEffect(() => { getCurrentWebview().setZoom(settings.zoom / 100).catch(() => {}); });

  return (
    <div class="app" classList={{ split: !!panel() }} style={{ "--light": `${settings.brightness / 100}`, "--side": settings.sidebar ? `${settings.sidebar}px` : "initial", "--panel": settings.panel ? `${settings.panel}px` : "initial" }}>
      <TitleBar />
      <Sidebar />
      <main classList={{ start: !state.active }}>
        <div class="scroll" ref={scroller} onScroll={() => (pinned = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 60)}>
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
        <Composer />
      </main>
      <Show when={state.active && panel() === "changes"}><Changes /></Show>
      <Show when={panel() === "preview"}><Preview /></Show>
      <Show when={panel() === "context"}><ContextPanel /></Show>
      <Show when={panel() === "settings"}><SettingsPanel /></Show>
    </div>
  );
}
