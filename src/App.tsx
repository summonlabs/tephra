import { createEffect, createMemo, createSignal, For, on, onCleanup, onMount, Show, untrack } from "solid-js";
import { invoke, WEB } from "./bridge";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Changes, closeChanges } from "./Changes";
import { Find, Viewer } from "./chat";
import { copyCode } from "./code";
import { plainCommand } from "./command";
import { computer, lookHidden, onScreen } from "./computer";
import { ContextPanel } from "./ContextPanel";
import { Did, didShown, watchRoom } from "./DidPanel";
import { lookAgain } from "./folders";
import { onNotificationClick } from "./notify";
import { menu, panel, setMenu, setPanel } from "./panel";
import { before } from "./sync";
import { Left } from "./Left";
import { rpc } from "./bridge";
import { watchJobs } from "./jobs";
import { change, settings } from "./settings";
import { SettingsPanel } from "./SettingsPanel";
import { Held } from "./Tasks";
import { tick } from "./schedule";
import { feedLines, Turn, turns } from "./Turn";
import { lookForUpdate } from "./update";
import { WatchBar } from "./ShownTasks";
import { hideNotice, listenToModel, notice, undo } from "./own";
import { Preview } from "./Preview";
import { Button } from "@opencode/ui/button";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { Composer } from "./Composer";
import { Sidebar, Start, Stats } from "./Sidebar";
import { TitleBar } from "./TitleBar";
import { refreshTalkers, warm } from "./speak";
import { voice } from "./voice";
import { admit, openRemote, remote } from "./remote";
import { type Approval, connect, current, decide, followModel, newSession, open, pollReading, pollSpeed, sentCount, state, textOf } from "./store";

/** A device that opened the phone's address links with the number it shows, typed here. So only one in the user's hand gets in. */
function Knocks() {
  const [wrong, setWrong] = createSignal(false);
  let box!: HTMLInputElement;
  const take = (typed: string) => {
    const digits = typed.replace(/\D/g, "");
    setWrong(false);
    if (digits.length < 6) return;
    const found = remote.knocks.find((k) => k.number.replace(/\D/g, "") === digits);
    // Another device may be waiting too, so the box is empty for its number.
    box.value = "";
    if (found) return void admit(found, true);
    setWrong(true);
  };
  return (
    <Show when={remote.knocks.length}>
      <div class="knock" role="dialog" aria-label="Link a device">
        <div>{remote.knocks.length > 1 ? "Some devices want" : `${remote.knocks[0].name} wants`} to link to Tephra</div>
        <input ref={box} class="digits" inputMode="numeric" autocomplete="off" maxLength={7} placeholder="000 000" aria-label="Six-digit number" onInput={(e) => take(e.currentTarget.value)} />
        <Left until={Math.min(...remote.knocks.map((k) => k.until))} />
        <small classList={{ minus: wrong() }}>{wrong() ? "That is not the number on the device." : "Type the number the device shows."}</small>
        <div class="buttons"><Button onClick={() => { setWrong(false); [...remote.knocks].forEach((k) => admit(k, false)); }}>Don't link</Button></div>
      </div>
    </Show>
  );
}

function Ask(p: { a: Approval }) {
  return (
    <div class="ask">
      <div>{p.a.kind === "command" ? "Run this command?" : p.a.kind === "computer" ? "Do this on your screen?" : "Apply this change?"}</div>
      <Show when={p.a.kind === "computer"}><pre>{onScreen(p.a.tool!, p.a.args)}</pre></Show>
      <Show when={p.a.command}><pre>{plainCommand(p.a.command!)}</pre></Show>
      <Show when={p.a.reason}><div class="dim">{p.a.reason}</div></Show>
      <div class="buttons">
        <Button variant="contrast" onClick={() => decide(p.a, "accept")}>Approve</Button>
        <Button onClick={() => decide(p.a, "acceptForSession")}>Approve for this chat</Button>
        <Button onClick={() => decide(p.a, "decline")}>Deny</Button>
      </div>
    </div>
  );
}

export function App() {
  let scroller!: HTMLDivElement;
  let content!: HTMLDivElement;
  let pinned = true, lastTop = 0;
  /** When the reader last scrolled by hand, and whether they hold the scrollbar. */
  let byHand = 0, holding = false;
  const hand = () => { byHand = Date.now(); };
  const [far, setFar] = createSignal(false), [finding, setFinding] = createSignal(false);
  const howFar = () => {
    const below = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
    setFar(below > Math.max(400, scroller.clientHeight));
    return below;
  };
  const scrolled = () => {
    const below = howFar();
    // Only the reader going up stops the following. New text also moves the end away, and steps that fold away or a page
    // that comes back on a phone make the browser itself go up. Neither must stop it.
    if (below < 60) pinned = true;
    else if (scroller.scrollTop < lastTop - 2 && (holding || finding() || Date.now() - byHand < 1000)) pinned = false;
    lastTop = scroller.scrollTop;
  };
  const toEnd = () => { if (pinned) scroller.scrollTo(0, scroller.scrollHeight); };
  const latest = () => { pinned = true; scroller.scrollTo({ top: scroller.scrollHeight, behavior: "smooth" }); };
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
  const ids = createMemo(() => [...turns().keys()]);
  const approvals = () => state.approvals.filter((a) => a.threadId === state.active);

  onMount(refreshTalkers);
  // The voice is made ready while the user still speaks, so that the first answer does not wait for it.
  createEffect(() => { if (voice.free && voice.stage === "listening") warm(); });
  onMount(() => {
    watchRoom();
    // In a browser all of this comes from the window.
    if (!WEB) {
      connect();
      openRemote();
      const clocks = [setInterval(pollSpeed, 1000), setInterval(pollReading, 200), setInterval(followModel, 3000), setInterval(watchJobs, 3000), setInterval(() => { if (computer.hidden || Object.values(state.sessions).some((s) => s.turn)) lookHidden(); }, 1500), setInterval(lookForUpdate, 6 * 3600_000), setInterval(tick, 5000)];
      lookForUpdate();
      listenToModel().catch((e) => console.error(e));
      addEventListener("focus", lookAgain);
      const clicks = onNotificationClick((id) => state.sessions[id] && open(id));
      onCleanup(() => { removeEventListener("focus", lookAgain); clocks.forEach(clearInterval); clicks.then((off) => off()); });
    }
    // Follow new output only while the reader is at the bottom.
    const watch = new ResizeObserver(() => { toEnd(); howFar(); });
    watch.observe(content);
    watch.observe(scroller);
    // A phone stops the page while it is away. After a minute the reader wants what is new, and it comes in pieces.
    let away = 0;
    const back = () => {
      if (document.hidden) { away = Date.now(); return; }
      if (WEB && away && Date.now() - away > 60_000 && current()?.turn) pinned = true;
      toEnd(); requestAnimationFrame(toEnd); setTimeout(toEnd, 400);
    };
    const letGo = () => { holding = false; };
    const press = (e: PointerEvent) => { if (e.pointerType === "mouse" && e.target === scroller) holding = true; };
    document.addEventListener("visibilitychange", back);
    addEventListener("pageshow", back);
    addEventListener("pointerup", letGo);
    scroller.addEventListener("wheel", hand, { passive: true });
    scroller.addEventListener("touchmove", hand, { passive: true });
    scroller.addEventListener("pointerdown", press);
    const keys = (e: KeyboardEvent) => {
      if (["PageUp", "PageDown", "Home", "End", "ArrowUp", "ArrowDown", " "].includes(e.key)) hand();
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") { e.preventDefault(); newSession(); }
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "e") { e.preventDefault(); if (!e.repeat) invoke("explore", { folder: current()?.cwd ?? state.folder }).catch(() => {}); }
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") { e.preventDefault(); if (state.active) { setFinding(true); document.querySelector<HTMLInputElement>(".find-bar input")?.select(); } }
      if (e.altKey && !e.ctrlKey && !e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); jump(e.key === "ArrowUp" ? -1 : 1); }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "b") { e.preventDefault(); if (!e.repeat) change({ bare: !settings.bare }); }
      if ((e.ctrlKey || e.metaKey) && e.key === ",") { e.preventDefault(); setPanel(panel() === "settings" ? "" : "settings"); }
    };
    addEventListener("keydown", keys);
    addEventListener("click", copyCode);
    onCleanup(() => { watch.disconnect(); document.removeEventListener("visibilitychange", back); removeEventListener("pageshow", back); removeEventListener("pointerup", letGo); removeEventListener("keydown", keys); removeEventListener("click", copyCode); });
  });
  createEffect(on(() => state.active, () => { pinned = true; lastTop = 0; setFar(false); setFinding(false); closeChanges(); }));
  createEffect(on(sentCount, () => { pinned = true; requestAnimationFrame(() => scroller.scrollTo(0, scroller.scrollHeight)); }, { defer: true }));
  createEffect(() => {
    if (WEB) document.documentElement.style.setProperty("zoom", `${settings.zoom / 100}`);
    else getCurrentWebview().setZoom(settings.zoom / 100).catch(() => {});
  });
  if (!WEB) {
    createEffect(() => { const choice = { ...settings.readout, precision: settings.precision }; invoke("readout", { choice }).catch((e) => console.error(e)); });
    createEffect(() => { const choice = { ...settings.pointer, recorded: settings.readout.recorded, talks: settings.speak.on && voice.free && !!voice.stage }; settings.computer; invoke("computer_pointer", { choice }).catch((e) => console.error(e)); });
    // Basalt knows when it reads and writes. What the writing is, and that a tool is at work, only the chat knows.
    const working = () => (current()?.turn ? current() : Object.values(state.sessions).find((x) => x.turn));
    const word = createMemo(() => {
      const s = working();
      if (!s) return "";
      if (computer.hidden) return `In ${computer.hidden.split(/[:—]| - /)[0].trim().slice(0, 24)}, hidden`;
      const last = s.items.at(-1);
      switch (last?.type) {
        case "reasoning": return "Thinking";
        case "agentMessage": return "Writing";
        case "mcpToolCall": return last.status !== "inProgress" ? "Thinking" : last.server === "tephra" ? "Using Tephra" : last.server !== "computer" ? "Using a tool" : /^wait/.test(last.tool) ? "Waiting" : "Using the screen";
        case "commandExecution": return last.status === "inProgress" ? "Running a command" : "Thinking";
        case "contextCompaction": return "Compacting";
        default: return "Thinking";
      }
    });
    const phaseKey = createMemo(() => {
      const w = word();
      if (!w) return "";
      const s = working();
      const last = s?.items.at(-1);
      return `${s?.id ?? ""}|${s?.turn ?? ""}|${w}|${last?.id ?? ""}`;
    });
    let lastKey = "";
    let phaseBegan = 0;
    createEffect(() => {
      const key = phaseKey();
      if (key !== lastKey) {
        lastKey = key;
        phaseBegan = key ? Date.now() : 0;
      }
      if (!settings.readout.on) return;
      invoke("readout_doing", { word: word(), seconds: phaseBegan ? Math.max(0, Date.now() - phaseBegan) / 1000 : null }).catch(() => {});
    });
    // The end of the chat for the screen: what was said and thought, what the model does now, and what you are saying.
    const feed = createMemo(() => {
      if (!settings.readout.on || !settings.readout.feed) return [];
      const s = current()?.turn ? current() : Object.values(state.sessions).find((x) => x.turn) ?? current();
      const lines = feedLines(s?.items.slice(-60) ?? [], !!s?.turn, settings.view);
      if (voice.heard) lines.push(["user", voice.heard]);
      return lines.slice(-12);
    });
    let due = 0;
    // An answer grows many times a second. The screen gets it a few times.
    createEffect(() => { feed(); due ||= window.setTimeout(() => { due = 0; invoke("readout_feed", { lines: untrack(feed) }).catch(() => {}); }, 150); });
  }
  createEffect(() => { const on = settings.tray; if (!WEB) invoke("tray", { on }).catch((e) => console.error(e)); });
  // On a phone the list and the panels cover the chat, so choosing something uncovers it again.
  createEffect(on(() => [state.active, state.fresh, panel()], () => setMenu(false), { defer: true }));

  return (
    <div class="app" classList={{ split: !!panel(), did: didShown(), web: WEB, menu: menu(), bare: settings.bare }} style={{ "--light": `${settings.brightness / 100}`, "--side": settings.sidebar ? `${settings.sidebar}px` : "initial", "--panel": settings.panel ? `${settings.panel}px` : "initial" }}>
      <TitleBar />
      <Sidebar />
      <Show when={menu()}><div class="shade" onClick={() => setMenu(false)} /></Show>
      <Viewer />
      <Knocks />
      <main classList={{ start: !state.active }}>
        <div class="scroll" ref={scroller} onScroll={scrolled}>
          <div class="content" ref={content}>
            <Show when={current()} fallback={
              <Start />
            }>
              <Show when={before()}><Button class="earlier" onClick={() => rpc("earlier", [])}>Show earlier messages</Button></Show>
              <For each={ids()}>{(id, i) => <Turn id={id} last={i() === ids().length - 1} />}</For>
              <For each={approvals()}>{(a) => <Ask a={a} />}</For>
              <Show when={!WEB}><Held /></Show>
              <Show when={current()!.error}><div class="error">{current()!.error}</div></Show>
            </Show>
            <Show when={state.active && state.phase !== "ready"}><div class="error">{state.message}</div></Show>
          </div>
        </div>
        <Show when={finding()}><Find in={() => content} close={() => { setFinding(false); document.querySelector<HTMLElement>(".composer textarea")?.focus(); }} /></Show>
        <div class="latest"><Show when={far() && state.active}><IconButton size="large" variant="neutral" icon={<Icon name="arrow-up" />} onClick={latest} aria-label="Jump to latest" title="Jump to latest" /></Show></div>
        <Show when={notice()}>
          <div class="own" role="status"><span title={notice()!.words}>{notice()!.words}</span><Show when={notice()!.undo}><Button size="small" onClick={undo}>{notice()!.label ?? "Undo"}</Button></Show><IconButton variant="ghost" icon={<Icon name="close" />} onClick={hideNotice} aria-label="Dismiss" title="Dismiss" /></div>
        </Show>
        <Show when={!WEB}><WatchBar /></Show>
        <Composer />
        <Show when={WEB}><Stats class="below" /></Show>
      </main>
      <Show when={didShown()}><Did /></Show>
      <Show when={state.active && panel() === "changes"}><Changes /></Show>
      <Show when={panel() === "preview"}><Preview /></Show>
      <Show when={panel() === "context"}><ContextPanel /></Show>
      <Show when={panel() === "settings"}><SettingsPanel /></Show>
    </div>
  );
}
