import { version } from "../package.json";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import logo from "../src-tauri/icons/tephra.svg";
import { Icon } from "@opencode/ui/icon";
import { WEB } from "./bridge";
import { DidButton } from "./DidPanel";
import { menu, setMenu } from "./panel";
import { change, settings } from "./settings";
import { current, exportSession, newSession } from "./store";

const NAME = import.meta.env.DEV ? "Tephra Development" : "Tephra";
// Windows draws its own caption buttons this way; the kit has no icons for them.
const Caption = (p: { d: string }) => <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d={p.d} fill="none" stroke="currentColor" /></svg>;

/** Puts the list of chats out of the way, or back. */
const Aside = () => (
  <button class="aside" onClick={() => change({ bare: !settings.bare })} title={`${settings.bare ? "Show" : "Hide"} the sidebar (Ctrl+B)`} aria-label={settings.bare ? "Show the sidebar" : "Hide the sidebar"} aria-pressed={!settings.bare}>
    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="1.5" y="2.5" width="13" height="11" rx="2" fill="none" stroke="currentColor" /><path d="M6 2.5v11" stroke="currentColor" /><Show when={!settings.bare}><path d="M2 3h4v10H2z" fill="currentColor" opacity=".35" /></Show></svg>
  </button>
);

// The name of the browser's tab.
if (WEB) document.title = `Tephra ${version}`;

/** A browser has a window of its own; what it lacks on a phone is the way to the list of chats. */
export const TitleBar = () => (WEB ? (
  <header class="titlebar">
    <button class="list" onClick={() => setMenu(!menu())} aria-label="Chats" aria-expanded={menu()}><svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true"><path d="M2 4h12M2 8h12M2 12h12" stroke="currentColor" stroke-linecap="round" /></svg></button>
    <Aside />
    <img src={logo} alt="" />
    <span class="name" title={current()?.title}>{current() ? `${version} · ${current()!.title}` : `Tephra ${version}`}</span>
    <Show when={current()}><button class="export" onClick={() => exportSession(current()!.id)} title="Save this chat as readable text" aria-label="Export chat"><Icon name="arrow-down-to-line" /><span>Export chat</span></button></Show>
    <button class="list" onClick={() => newSession()} aria-label="New chat"><Icon name="new-session" /></button>
  </header>
) : <Own />);

function Own() {
  const win = getCurrentWindow();
  const [max, setMax] = createSignal(false);
  onMount(async () => {
    const look = async () => setMax(await win.isMaximized());
    look();
    const off = win.onResized(look);
    onCleanup(() => off.then((f) => f()));
  });
  return (
    <header class="titlebar" data-tauri-drag-region>
      <Aside />
      <img src={logo} alt="" data-tauri-drag-region />
      <span class="name" title={current()?.title} data-tauri-drag-region>{current() ? `${NAME} · ${current()!.title}` : NAME}</span>
      <Show when={current()}><button class="export" onClick={() => exportSession(current()!.id)} title="Save this chat as readable text or as the full log"><Icon name="arrow-down-to-line" />Export chat</button></Show>
      <DidButton />
      <button onClick={() => win.minimize()} aria-label="Minimize"><Caption d="M1.5 6.5h9" /></button>
      <button onClick={() => win.toggleMaximize()} aria-label={max() ? "Restore" : "Maximize"}><Caption d={max() ? "M1.5 4.5h6v6h-6zM4.5 4.5v-3h6v6h-3" : "M1.5 1.5h9v9h-9z"} /></button>
      <button class="quit" onClick={() => win.close()} aria-label="Close"><Caption d="M1.5 1.5l9 9M10.5 1.5l-9 9" /></button>
    </header>
  );
}
