// The few pieces every screen shares, each a thin wrapper around OpenCode's interface kit.
import { Collapsible } from "@opencode/ui/collapsible";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { ResizeHandle } from "@opencode/ui/resize-handle";
import { Select } from "@opencode/ui/select";
import { Show, type JSX } from "solid-js";
import { setPanel } from "./panel";
import { change } from "./settings";

export function Tool(p: { icon: string; label: string; title?: string; onClick: () => void; class?: string }) {
  return <IconButton class={p.class} variant="ghost-muted" icon={<Icon name={p.icon} />} aria-label={p.label} title={p.title ?? p.label} onClick={p.onClick} />;
}

/** A line that opens to show more. What is inside is drawn only while it is open. */
export function Fold(p: { class?: string; head: JSX.Element; children: JSX.Element; start?: boolean; open?: boolean; onOpen?: (open: boolean) => void }) {
  return (
    <Collapsible variant="ghost" class={`fold ${p.class ?? ""}`} defaultOpen={p.start} open={p.open} onOpenChange={p.onOpen}>
      <Collapsible.Trigger>{p.head}<Collapsible.Arrow /></Collapsible.Trigger>
      <Collapsible.Content>{p.children}</Collapsible.Content>
    </Collapsible>
  );
}

/** A file in a message. Where there is no room the end of its name still shows, as that tells what it is. */
export function FileName(p: { name: string; about: string }) {
  const at = () => { const n = p.about.startsWith("folder") ? -1 : p.name.lastIndexOf("."); return Math.max(0, (n > 0 && p.name.length - n < 9 ? n : p.name.length) - 5); };
  return (
    <>
      <Icon name={p.about.startsWith("folder") ? "folder" : "file-document"} />
      <span class="named"><span class="of"><span>{p.name.slice(0, at())}</span><span>{p.name.slice(at())}</span></span><small>{p.about}</small></span>
    </>
  );
}

export type Choice = { value: string; label: string; hint?: string };
export function Pick(p: { label: string; value: string; choices: Choice[]; up?: boolean; disabled?: boolean; onPick: (value: string) => void }) {
  return (
    <Select aria-label={p.label} options={p.choices} current={p.choices.find((c) => c.value === p.value)} value={(c) => c.value} label={(c) => c.label}
      disabled={p.disabled} placement={p.up ? "top-start" : "bottom-end"} onSelect={(c) => c && c.value !== p.value && p.onPick(c.value)}>
      {(c) => <span class="choice"><span>{c.label}</span><Show when={c.hint}><small>{c.hint}</small></Show></span>}
    </Select>
  );
}

const LEAST = { sidebar: 200, panel: 300 }, CHAT = 340;
/** The edge between a side and the chat. Drag to resize, double click to put it back. */
export function Edge(p: { of: "sidebar" | "panel" }) {
  let mark!: HTMLSpanElement;
  const most = () => {
    // In a narrow window the right panel lies over the chat, so only the window's edge is in its way.
    if (innerWidth <= 1050) return innerWidth * (p.of === "panel" ? 0.95 : 0.4);
    const other = document.querySelector<HTMLElement>(p.of === "panel" ? "aside" : ".side-panel")?.offsetWidth ?? 0;
    return innerWidth - other - CHAT;
  };
  return (
    <>
      <span ref={mark} hidden />
      <ResizeHandle direction="horizontal" edge={p.of === "panel" ? "start" : "end"} size={mark.parentElement!.offsetWidth} min={LEAST[p.of]} max={most()}
        onResize={(w) => change(p.of, Math.round(w))} onDblClick={() => change(p.of, 0)} title="Drag to resize, double click to reset"
        onDraggingChange={(on) => document.body.classList.toggle("dragging", on)} />
    </>
  );
}

export function SidePanel(p: { label: string; class?: string; head: JSX.Element; children: JSX.Element }) {
  return (
    <section class={`side-panel ${p.class ?? ""}`} aria-label={p.label}>
      <Edge of="panel" />
      <header>{p.head}<Tool icon="close" label="Close panel" onClick={() => setPanel("")} /></header>
      {p.children}
    </section>
  );
}
