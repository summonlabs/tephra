import { getCurrentWindow } from "@tauri-apps/api/window";
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import logo from "../src-tauri/icons/tephra.svg";
import { Icon } from "@opencode/ui/icon";
import { current, exportSession } from "./store";

const NAME = import.meta.env.DEV ? "Tephra Development" : "Tephra";
// Windows draws its own caption buttons this way; the kit has no icons for them.
const Caption = (p: { d: string }) => <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d={p.d} fill="none" stroke="currentColor" /></svg>;

export function TitleBar() {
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
      <img src={logo} alt="" data-tauri-drag-region />
      <span class="name" data-tauri-drag-region>{current() ? `${NAME} · ${current()!.title}` : NAME}</span>
      <Show when={current()}><button class="export" onClick={() => exportSession(current()!.id)} title="Save this session as readable text or as the full log"><Icon name="arrow-down-to-line" />Export session</button></Show>
      <button onClick={() => win.minimize()} aria-label="Minimize"><Caption d="M1.5 6.5h9" /></button>
      <button onClick={() => win.toggleMaximize()} aria-label={max() ? "Restore" : "Maximize"}><Caption d={max() ? "M1.5 4.5h6v6h-6zM4.5 4.5v-3h6v6h-3" : "M1.5 1.5h9v9h-9z"} /></button>
      <button class="quit" onClick={() => win.close()} aria-label="Close"><Caption d="M1.5 1.5l9 9M10.5 1.5l-9 9" /></button>
    </header>
  );
}
