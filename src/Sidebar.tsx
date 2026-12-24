import { version } from "../package.json";
// The session list, grouped by folder, and the start screen.
import { Button } from "@opencode/ui/button";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { Menu } from "@opencode/ui/menu";
import { Spinner } from "@opencode/ui/spinner";
import { TextInput } from "@opencode/ui/text-input";
import { createMemo, createSignal, For, Show } from "solid-js";
import { fileName } from "./Changes";
import { Edge, Tool } from "./parts";
import { UpdateNotice } from "./UpdateNotice";
import { short } from "./ContextPanel";
import { toggle, toggleContext } from "./panel";
import { settings } from "./settings";
import { archive, compactNow, exportSession, fork, isChat, keyOf, current, currentModel, newSession, open, pin, remove, rename, state } from "./store";

const CHATS = "chats", PINNED = "pinned", ARCHIVED = "archived";
const groupOf = (s: { id: string; cwd: string }) =>
  settings.archived.includes(s.id) ? ARCHIVED : settings.pinned.includes(s.id) ? PINNED : isChat(s.cwd) ? CHATS : keyOf(s.cwd);
const recent = createMemo(() => Object.values(state.sessions).filter((s) => !s.hidden).sort((a, b) => b.updated - a.updated));

function Row(p: { id: string }) {
  const [mode, setMode] = createSignal<"" | "rename" | "delete">("");
  const s = () => state.sessions[p.id];
  const save = (title: string) => {
    if (mode() !== "rename") return;
    setMode("");
    rename(p.id, title.trim());
  };
  return (
    <div class="session" classList={{ on: p.id === state.active }}>
      <Show when={mode() === "rename"} fallback={
        <button class="pick" onClick={() => open(p.id)} onDblClick={() => setMode("rename")} title={s()?.title}>
          <Show when={state.approvals.some((a) => a.threadId === p.id)} fallback={<Show when={s()?.turn || s()?.checking}><Spinner class="working" /></Show>}>
            <span class="wait">needs you</span>
          </Show>
          {s()?.title}
        </button>
      }>
        <input value={s()?.title} aria-label="Session name" ref={(el) => queueMicrotask(() => { el.focus(); el.select(); })}
          onBlur={(e) => save(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") save(e.currentTarget.value);
            if (e.key === "Escape") setMode("");
          }} />
      </Show>
      <Show when={mode() === ""}>
        <Menu placement="bottom-end">
          <Menu.Trigger as={IconButton} class="tools" size="small" variant="ghost-muted" icon={<Icon name="outline-dots" />} aria-label="Session menu" />
          <Menu.Portal>
            <Menu.Content>
              <Menu.Item onSelect={() => pin(p.id, !settings.pinned.includes(p.id))}>{settings.pinned.includes(p.id) ? "Unpin" : "Pin"}</Menu.Item>
              <Menu.Item onSelect={() => setMode("rename")}>Rename</Menu.Item>
              <Menu.Item onSelect={() => fork(p.id)}>Fork</Menu.Item>
              <Menu.Item onSelect={() => exportSession(p.id)}>Export</Menu.Item>
              <Menu.Item onSelect={() => navigator.clipboard.writeText(p.id)}>Copy session ID</Menu.Item>
              <Show when={p.id === state.active && !s()?.turn}><Menu.Item onSelect={compactNow}>Compact now</Menu.Item></Show>
              <Show when={settings.archived.includes(p.id)} fallback={<Show when={!s()?.turn}><Menu.Item onSelect={() => archive(p.id, true)}>Archive</Menu.Item></Show>}>
                <Menu.Item onSelect={() => archive(p.id, false)}>Bring back</Menu.Item>
              </Show>
              <Menu.Item onSelect={() => setMode("delete")}>Delete</Menu.Item>
            </Menu.Content>
          </Menu.Portal>
        </Menu>
      </Show>
      <Show when={mode() === "delete"}>
        <span class="sure">
          <Button size="small" variant="danger" onClick={() => remove(p.id)}>Delete</Button>
          <Button size="small" onClick={() => setMode("")}>Keep</Button>
        </span>
      </Show>
    </div>
  );
}

export function Sidebar() {
  const [find, setFind] = createSignal("");
  const [old, setOld] = createSignal(false);
  const shown = createMemo(() => {
    const words = find().toLowerCase().split(/\s+/).filter(Boolean);
    return recent().filter((s) => words.every((w) => `${s.title} ${s.cwd}`.toLowerCase().includes(w)));
  });
  // Plain strings, so rows keep their place (and an open rename box) while titles and times change.
  const place = (key: string) => (key === PINNED ? 0 : key === ARCHIVED ? 2 : 1);
  const folders = createMemo(() => [...new Set(shown().map(groupOf))].sort((a, b) => place(a) - place(b)));
  return (
    <aside>
      <Edge of="sidebar" />
      <Button class="new" size="large" icon="new-session" onClick={() => newSession()} title="Ctrl+N">New session</Button>
      <TextInput class="find" type="search" leadingIcon={<Icon name="magnifying-glass" />} placeholder="Search sessions" aria-label="Search sessions" value={find()} onInput={(e) => setFind(e.currentTarget.value)} />
      <nav>
        <For each={folders()} fallback={<Show when={find()}><div class="dim none">No sessions match.</div></Show>}>{(key) => {
          const mine = createMemo(() => shown().filter((s) => groupOf(s) === key));
          return (
            <section>
              <Show when={place(key) === 1} fallback={
                <h2><Show when={key === ARCHIVED} fallback={<span>Pinned</span>}>
                  <button aria-expanded={old() || !!find()} onClick={() => setOld(!old())}>Archived ({mine().length})</button>
                </Show></h2>
              }>
                <h2 title={key === CHATS ? state.chats : mine()[0]?.cwd}>
                  <span>{key === CHATS ? "Chats" : fileName(mine()[0]?.cwd ?? key)}</span>
                  <Tool icon="plus" label="New session here" onClick={() => newSession(key === CHATS ? "" : mine()[0].cwd)} />
                </h2>
              </Show>
              <Show when={key !== ARCHIVED || old() || find()}><For each={mine().map((s) => s.id)}>{(id) => <Row id={id} />}</For></Show>
            </section>
          );
        }}</For>
      </nav>
      <UpdateNotice />
      <footer>
        <button class="stats" onClick={() => toggleContext(false)} title="Context">
          <Show when={state.phase === "ready"} fallback={<span>Connecting</span>}>
            <Show when={settings.bar.speed}><span><b>{state.speed.tokS ? state.speed.tokS.toFixed(0) : "–"}</b> tok/s</span></Show>
            <Show when={settings.bar.prefill && state.reading?.done != null} fallback={<Show when={settings.bar.cache}><span><b>{!state.speed.tokS ? "–" : state.speed.cache > 0.995 && state.speed.cache < 1 ? (Math.floor(state.speed.cache * 1000) / 10).toFixed(1) + "%" : (state.speed.cache * 100).toFixed(0) + "%"}</b> cached</span></Show>}>
              <span><b>{Math.floor((state.reading!.done! / state.reading!.total) * 100)}%</b> read</span>
            </Show>
            <Show when={settings.bar.context && (currentModel()?.context_length || current()?.window)}><span><b>{!current()?.tokens && current()?.items.length && !current()!.turn ? "–" : short(current()?.tokens ?? 0)}</b> of {short(currentModel()?.context_length || current()!.window)}</span></Show>
            <Show when={settings.bar.prefill && (state.reading?.speed || state.prefilled)}><span class="right"><b>{short(state.reading?.speed || state.prefilled)}</b> prefill</span></Show>
            <Show when={settings.bar.gpu && state.basalt.gpu}><span><b>{(state.basalt.gpu.mem_used / 2 ** 30).toFixed(1)}</b> GB</span></Show>
          </Show>
        </button>
        <span class="version">{version}</span>
        <Tool icon="window-analytics" label="All sessions" onClick={() => toggleContext(true)} />
        <Tool icon="settings-gear" label="Settings" title="Settings (Ctrl+,)" onClick={() => toggle("settings")} />
      </footer>
    </aside>
  );
}

const KEYS = [["Ctrl+D", "Dictate"], ["Ctrl+H", "Hands-free"], ["Ctrl+U", "Use this PC"]];

export function Start() {
  return (
    <div class="empty">
      <h1 aria-label="Tephra">
        <svg viewBox="0 0 744 70" aria-hidden="true">
          <path d="M0 5.5H100M50 5.5V70M128 5.5H216M128 35H216M128 64.5H216M250 70V5.5H323Q344 5.5 344 24.5T323 43.5H250M378 0V70M472 0V70M378 35H472M506 70V5.5H579Q600 5.5 600 24.5T579 43.5H506M560 43.5L606 78M624 78L678 5.5H684L738 78" />
        </svg>
      </h1>
      <p class="made">The coding harness for <b>Basalt</b></p>
      <Show when={state.phase !== "ready"}><p>{state.message || "Connecting to Basalt…"}</p></Show>
      <ul class="keys" aria-label="Shortcuts">
        <For each={KEYS}>{([key, what]) => <li><kbd>{key}</kbd> {what}</li>}</For>
      </ul>
    </div>
  );
}
