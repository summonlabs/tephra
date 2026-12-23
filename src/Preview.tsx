// A page served from this PC, shown beside the chat. Other links open in the browser.
import { invoke } from "@tauri-apps/api/core";
import { createSignal, Show } from "solid-js";
import { TextInput } from "@opencode/ui/text-input";
import { SidePanel, Tool } from "./parts";
import { setPanel } from "./panel";

const [page, setPage] = createSignal({ url: "" });

/** The address of a page on this PC, or null. Servers also print 0.0.0.0, which is no address to visit. */
function local(address: string) {
  try {
    const url = new URL(address);
    if (url.hostname === "0.0.0.0") url.hostname = "127.0.0.1";
    return url.protocol === "http:" && ["localhost", "127.0.0.1"].includes(url.hostname) && url.origin !== location.origin ? url.href : null;
  } catch { return null; }
}
async function show(url: string) {
  await invoke("forget_pages");
  setPage({ url });
}
export async function follow(address: string) {
  const url = local(address);
  if (!url) return location.assign(address); // links.rs sends it to the browser
  await show(url);
  setPanel("preview");
}
const typed = (text: string) => /^\d+$/.test(text) ? `http://localhost:${text}` : /^https?:\/\//i.test(text) ? text : `http://${text}`;

export function Preview() {
  return (
    <SidePanel label="Preview" class="preview" head={
      <>
        <Tool icon="refresh" label="Reload" onClick={() => show(page().url)} />
        <TextInput aria-label="Address" spellcheck={false} value={page().url} onKeyDown={(e) => { const text = e.currentTarget.value.trim(); if (e.key === "Enter" && text) follow(typed(text)); }} />
        <Tool icon="outline-square-arrow" label="Open in browser" onClick={() => location.assign(page().url)} />
      </>
    }>
      <Show when={page()} keyed>{(p) => <iframe src={p.url} title="Preview" allow="fullscreen; autoplay; gamepad" sandbox="allow-scripts allow-same-origin allow-forms allow-modals allow-downloads allow-pointer-lock" />}</Show>
    </SidePanel>
  );
}
