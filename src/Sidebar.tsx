// The session list, grouped by folder, and the start screen.
import { Button } from "@opencode/ui/button";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { Menu } from "@opencode/ui/menu";
import { Spinner } from "@opencode/ui/spinner";
import { TextInput } from "@opencode/ui/text-input";
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { version } from "../package.json";
import { WEB } from "./bridge";
import { fileName } from "./Changes";
import { Edge, Tool } from "./parts";
import { UpdateNotice } from "./UpdateNotice";
import { short } from "./ContextPanel";
import { toggle, toggleContext } from "./panel";
import { drag } from "./drag";
import { change, fmtPct, settings } from "./settings";
import { doneIn, isOpen } from "./plan";
import { archive, compactNow, exportSession, fork, isChat, keyOf, current, currentModel, newSession, open, pin, remove, removeAll, rename, sentence, state } from "./store";
import { renameFolder } from "./folders";

const CHATS = "chats", PINNED = "pinned", ARCHIVED = "archived";
const groupOf = (s: { id: string; cwd: string }) =>
  settings.archived.includes(s.id) ? ARCHIVED : settings.pinned.includes(s.id) ? PINNED : isChat(s.cwd) ? CHATS : keyOf(s.cwd);
const recent = createMemo(() => Object.values(state.sessions).filter((s) => !s.hidden).sort((a, b) => b.updated - a.updated));

/** The newest first, but those that were dragged keep the order they were given. */
const inOrder = (list: typeof state.sessions[string][]) => {
  const at = new Map((settings.order as string[]).map((id, n) => [id, n]));
  return [...list].sort((a, b) => (at.get(a.id) ?? -1) - (at.get(b.id) ?? -1) || b.updated - a.updated);
};
/** Puts one chat of a group, or one folder, elsewhere. The list may have changed while it was held. */
function reorder(ids: string[], from: number, to: number, now: string[], what: "order" | "folders" = "order") {
  const list = ids.filter((id) => now.includes(id) || id === ids[from]);
  const [moved] = ids.slice(from, from + 1), next = ids[to];
  list.splice(list.indexOf(moved), 1);
  const place = list.indexOf(next);
  list.splice(place < 0 ? list.length : place + (to > from ? 1 : 0), 0, moved);
  const group = [...now.filter((id) => !ids.includes(id)), ...list];
  change(what, [...settings[what].filter((id: string) => !group.includes(id)), ...group]);
}

/** The ticked chats, or nothing while the list is an ordinary one. */
const [ticked, setTicked] = createSignal<Set<string> | null>(null);

function Tick(p: { id: string; range: (id: string) => void }) {
  const on = () => !!ticked()?.has(p.id);
  const flip = () => setTicked((t) => { const now = new Set(t); if (!now.delete(p.id)) now.add(p.id); return now; });
  return (
    <div class="session" classList={{ on: on() }}>
      <label class="pick tick" title={state.sessions[p.id]?.title} onMouseDown={(e) => { if (e.shiftKey) e.preventDefault(); }}
        onClick={(e) => {
          // With Shift, Firefox does not pass a click on the words to the box, so the row takes it.
          if (e.shiftKey) { e.preventDefault(); setTimeout(() => p.range(p.id)); }
          else if (e.target instanceof HTMLInputElement) { flip(); from = p.id; }
        }}>
        <input type="checkbox" checked={on()} />
        <span><Show when={state.sessions[p.id]?.turn}><Spinner class="working" /></Show>{state.sessions[p.id]?.title}</span>
      </label>
    </div>
  );
}
/** Where a range that Shift extends begins. */
let from = "";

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
          <Show when={s() && !s()!.turn && isOpen(s()!.plan)}><span class="wait" title="A job with points left to do">{doneIn(s()!.plan)} of {s()!.plan.length}</span></Show>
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

/** The heading of a project. Its name is the name of the real folder, so changing one changes the other. */
function Folder(p: { path: string }) {
  const [editing, setEditing] = createSignal(false), [wrong, setWrong] = createSignal(""), [busy, setBusy] = createSignal(false);
  const save = async (name: string) => {
    if (!editing() || busy()) return;
    setBusy(true); setWrong("");
    try { await renameFolder(p.path, name.trim() || fileName(p.path)); setEditing(false); } catch (e) { setWrong(sentence(e)); }
    setBusy(false);
  };
  const leave = () => { setEditing(false); setWrong(""); };
  return (
    <>
      <h2 title={p.path}>
        <Show when={editing()} fallback={<>
          <span>{fileName(p.path)}</span>
          <Tool icon="edit" label="Rename folder" title="Rename this folder, here and on the PC" onClick={() => setEditing(true)} />
          <Tool icon="plus" label="New session here" onClick={() => newSession(p.path)} />
        </>}>
          <input value={fileName(p.path)} aria-label="Folder name" readOnly={busy()} ref={(el) => queueMicrotask(() => { el.focus(); el.select(); })} onInput={() => setWrong("")}
            onKeyDown={(e) => { if (e.key === "Enter") save(e.currentTarget.value); if (e.key === "Escape") { e.stopPropagation(); leave(); } }} onBlur={() => { if (!busy()) leave(); }} />
        </Show>
      </h2>
      <Show when={editing()}><p class="folder-note" classList={{ error: !!wrong() }}>{wrong() || "Enter renames the real folder on your PC, too."}</p></Show>
    </>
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
  const folders = createMemo(() => {
    const at = new Map((settings.folders as string[]).map((key, n) => [key, n]));
    return [...new Set(shown().map(groupOf))].sort((a, b) => place(a) - place(b) || (at.get(a) ?? -1) - (at.get(b) ?? -1));
  });
  const movable = () => folders().filter((key) => place(key) === 1);
  /** The chats on show, in their order. A closed archive is left out, so nothing goes that cannot be seen. */
  const seen = createMemo(() => folders().flatMap((key) => (key === ARCHIVED && !old() && !find() ? [] : inOrder(shown().filter((s) => groupOf(s) === key)).map((s) => s.id))));
  const chosen = createMemo(() => seen().filter((id) => ticked()?.has(id)));
  const range = (to: string) => {
    const [a, b] = [seen().indexOf(from), seen().indexOf(to)].sort((x, y) => x - y);
    setTicked((t) => new Set([...(t ?? []), ...(a < 0 ? [to] : seen().slice(a, b + 1))]));
    from = to;
  };
  const [sure, setSure] = createSignal(false), [busy, setBusy] = createSignal(false);
  const leave = () => { setTicked(null); setSure(false); from = ""; };
  // A changed choice has to be confirmed anew.
  createEffect(() => { chosen(); if (!busy()) setSure(false); });
  createEffect(() => {
    if (!ticked()) return;
    const key = (e: KeyboardEvent) => { if (e.key === "Escape" && !busy()) leave(); };
    document.addEventListener("keydown", key);
    onCleanup(() => document.removeEventListener("keydown", key));
  });
  const wipe = async () => {
    const ids = chosen();
    setBusy(true);
    await removeAll(ids).catch(() => {});
    setBusy(false);
    // One that could not be deleted stays ticked.
    const left = ids.filter((id) => state.sessions[id]);
    if (left.length && !WEB) { setSure(false); setTicked(new Set(left)); } else leave();
  };
  return (
    <aside>
      <Edge of="sidebar" />
      <Button class="new" size="large" icon="new-session" onClick={() => newSession()} title="Ctrl+N">New session</Button>
      <div class="finding">
      <TextInput class="find" type="search" leadingIcon={<Icon name="magnifying-glass" />} placeholder="Search sessions" aria-label="Search sessions" value={find()} onInput={(e) => setFind(e.currentTarget.value)} />
        <button class="choose" classList={{ on: !!ticked() }} aria-pressed={!!ticked()} aria-label="Select sessions" title="Select sessions to delete" disabled={busy() || (!ticked() && !seen().length)} onClick={() => (ticked() ? leave() : setTicked(new Set<string>()))}>
          <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path d="M2.5 2.5h11v11h-11zM5 8.2l2.2 2.2L11 6" fill="none" stroke="currentColor" /></svg>
        </button>
      </div>
      <Show when={ticked()}>
        <div class="chosen">
          <Show when={!sure()} fallback={<>
            <span>{busy() ? "Deleting…" : `Delete ${chosen().length} for good?`}</span>
            <Button size="small" variant="danger" disabled={busy()} onClick={wipe}>Delete</Button>
            <Button size="small" disabled={busy()} onClick={() => setSure(false)}>Keep</Button>
          </>}>
            <label class="tick"><input type="checkbox" checked={!!seen().length && chosen().length === seen().length} ref={(el) => createEffect(() => { el.indeterminate = chosen().length > 0 && chosen().length < seen().length; })} onChange={(e) => setTicked(new Set<string>(e.currentTarget.checked ? seen() : []))} /><span>All ({seen().length})</span></label>
            <Button size="small" variant="danger" disabled={!chosen().length} onClick={() => setSure(true)}>Delete{chosen().length ? ` ${chosen().length}` : ""}</Button>
            <Button size="small" onClick={leave}>Cancel</Button>
          </Show>
        </div>
      </Show>
      <nav>
        <For each={folders()} fallback={<Show when={find()}><div class="dim none">No sessions match.</div></Show>}>{(key) => {
          const mine = createMemo(() => inOrder(shown().filter((s) => groupOf(s) === key)));
          const hold = (e: PointerEvent & { currentTarget: HTMLElement }) => {
            const row = (e.target as Element).closest<HTMLElement>(".session");
            if (find() || ticked()) return;
            if (!row) {
              // Its heading moves the whole folder.
              if (place(key) !== 1 || !(e.target as Element).closest("h2") || (e.target as Element).closest("button")) return;
              const keys = movable(), all = [...e.currentTarget.parentElement!.querySelectorAll<HTMLElement>(":scope > .folder")];
              return drag(e, e.currentTarget, all, (a, b) => reorder(keys, a, b, movable(), "folders"));
            }
            const ids = mine().map((s) => s.id);
            drag(e, row, [...e.currentTarget.querySelectorAll<HTMLElement>(".session")], (a, b) => reorder(ids, a, b, mine().map((s) => s.id)));
          };
          return (
            <section classList={{ folder: place(key) === 1 }} onPointerDown={hold}>
              <Show when={place(key) === 1} fallback={
                <h2><Show when={key === ARCHIVED} fallback={<span>Pinned</span>}>
                  <button aria-expanded={old() || !!find()} onClick={() => setOld(!old())}>Archived ({mine().length})</button>
                </Show></h2>
              }>
                <Show when={key !== CHATS} fallback={<h2 title={state.chats}><span>Chats</span><Tool icon="plus" label="New session here" onClick={() => newSession("")} /></h2>}>
                  <Folder path={mine()[0]?.cwd ?? key} />
                </Show>
              </Show>
              <Show when={key !== ARCHIVED || old() || find()}><For each={mine().map((s) => s.id)}>{(id) => <Show when={ticked()} fallback={<Row id={id} />}><Tick id={id} range={range} /></Show>}</For></Show>
            </section>
          );
        }}</For>
      </nav>
      <UpdateNotice />
      <footer>
        <Stats />
        <Show when={!WEB}><span class="version">{version}</span></Show>
        <Tool icon="window-analytics" label="All sessions" onClick={() => toggleContext(true)} />
        <Tool icon="settings-gear" label="Settings" title="Settings (Ctrl+,)" onClick={() => toggle("settings")} />
      </footer>
    </aside>
  );
}

/** What Tephra waits for, in a few words. */
const waiting = () => (/^Basalt is not running/.test(state.message) ? "Basalt is off" : /loading a model/.test(state.message) ? "Basalt is loading" : "Connecting");
/** Basalt's numbers. On a phone, where the list is out of sight, they also stand under the message box. */
export function Stats(p: { class?: string }) {
  return (
    <button class={`stats ${p.class ?? ""}`} onClick={() => toggleContext(false)} title="Context">
      <Show when={state.phase === "ready"} fallback={<span>{waiting()}</span>}>
        <Show when={settings.bar.speed}><span><b>{state.speed.tokS ? state.speed.tokS.toFixed(0) : "–"}</b> tok/s</span></Show>
        <Show when={settings.bar.prefill && state.reading?.done != null} fallback={<Show when={settings.bar.cache}><span><b>{!state.speed.tokS ? "–" : fmtPct(state.speed.cache, settings.precision)}</b> cached</span></Show>}>
          <span><b>{fmtPct(state.reading!.done! / state.reading!.total, settings.precision)}</b> read</span>
        </Show>
        <Show when={settings.bar.context && (currentModel()?.context_length || current()?.window)}><span><b>{!current()?.tokens && current()?.items.length && !current()!.turn ? "–" : short(current()?.tokens ?? 0)}</b> of {short(currentModel()?.context_length || current()!.window)}</span></Show>
        <Show when={settings.bar.prefill && (state.reading?.speed || state.prefilled)}><span class="right"><b>{short(state.reading?.speed || state.prefilled)}</b> prefill</span></Show>
        <Show when={settings.bar.gpu && state.basalt.gpu}><span><b>{(state.basalt.gpu.mem_used / 2 ** 30).toFixed(1)}</b> GB</span></Show>
      </Show>
    </button>
  );
}

const KEYS = [["Ctrl+D", "Dictate"], ["Ctrl+H", "Hands-free"], ["Ctrl+U", "Use this PC"], ["/", "Commands"]];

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
