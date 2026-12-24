// Which panel is open on the right. Only one is at a time.
import { createSignal } from "solid-js";

export type Panel = "" | "changes" | "preview" | "context" | "settings";
export const [panel, setPanel] = createSignal<Panel>("");
export const toggle = (p: Panel) => setPanel(panel() === p ? "" : p);
/** Whether the list of chats is open. It always is where there is room for it. */
export const [menu, setMenu] = createSignal(false);
/** Whether the context view covers every session. */
export const [whole, setWhole] = createSignal(false);
/** Opens one of the context tabs, or closes the panel when that tab is already showing. */
export function toggleContext(all: boolean) {
  if (panel() === "context" && whole() === all) return setPanel("");
  setWhole(all);
  setPanel("context");
}
