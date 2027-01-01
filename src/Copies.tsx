// The button under a request that changed files, and the list of all copies in Settings.
import { Button } from "@opencode/ui/button";
import { Switch } from "@opencode/ui/switch";
import { createEffect, createMemo, createRoot, createSignal, For, Show } from "solid-js";
import { invoke, WEB } from "./bridge";
import { jobOf, leaveThem, question, undoWork } from "./own";
import { current, state } from "./store";
import { kept, refreshKept } from "./kept";
import { Fold } from "./parts";
import { filesOf, jobRequests, requests, turnsOf, type Kept, why } from "./undo";

/** What can be undone in the open chat. While the model works nothing is, so it is looked at only then. */
const groups = createRoot(() => {
  // On another device nobody tells when the copies were looked through, so it asks once the work has ended.
  if (WEB) createEffect(() => { if (state.active && !current()?.turn) setTimeout(refreshKept, 1500); });
  return createMemo(() => { const s = current(); return s && !s.turn ? requests(kept().turns, s.id, turnsOf(s.items)) : []; });
});

/** What a question is about, file by file, with the user's yes. */
function Asked(p: { turns: string[] }) {
  const mine = () => { const q = question(); return q && q.turns.some((t) => p.turns.includes(t)) ? q : null; };
  return (
    <Show when={mine()}>{(q) => (
      <div class="outcome">
        <Fold head={<span>{q().files.length === 1 ? "One file was left as it is" : `${q().files.length} files were left as they are`}</span>}>
          <ul><For each={q().files}>{([path, d]) => <li><code>{path}</code> <span class="dim">{why(d)}</span></li>}</For></ul>
        </Fold>
        <Button size="small" onClick={() => undoWork(q().turns, true)}>Put back anyway</Button>
        <Button size="small" onClick={leaveThem}>Leave as is</Button>
      </div>
    )}</Show>
  );
}

const canGoBack = (k: Kept) => k.files.some((f) => f.kept);
export function UndoButton(p: { turns: string[] }) {
  const [busy, setBusy] = createSignal(false);
  /** The whole job, under its last request, if it took more than that one. */
  const job = createMemo(() => {
    const s = current();
    if (!s || s.turn) return [];
    const j = jobOf(s), all = turnsOf(s.items), last = j?.last ?? all.at(-1)?.id;
    if (!j || !last || !p.turns.includes(last)) return [];
    const found = jobRequests(kept().turns, s.id, all, j.job, j.last).filter((g) => g.some(canGoBack));
    return found.length > 1 ? found : [];
  });
  const mine = createMemo(() => groups().filter((g) => g.some((k) => p.turns.includes(k.turn))).flat().filter(canGoBack));
  const go = async (all: Kept[]) => { setBusy(true); try { await undoWork(all.map((k) => k.turn)); } finally { setBusy(false); } };
  return (
    <>
      <Show when={mine().length || job().length}>
        <div class="outcome">
          <Show when={mine().length}><Button disabled={busy()} title="Puts the files back as they were before this" onClick={() => go(mine())}>Undo changes</Button></Show>
          <Show when={job().length}><Button disabled={busy()} title="Puts the files back as they were before the job began" onClick={() => go(job().flat())}>Undo the whole job ({job().length} requests)</Button></Show>
        </div>
      </Show>
      <Asked turns={[...p.turns, ...job().flat().map((k) => k.turn)]} />
    </>
  );
}

const mb = (n: number) => (n < 1e6 ? "under 1 MB" : `${Math.round(n / 1e6)} MB`);
export const copiesNow = () => (kept().on ? mb(kept().size) : "Off");
export function Copies() {
  void refreshKept();
  const shown = createMemo(() => kept().turns.filter((k) => k.files.length && k.over).reverse());
  const forget = (turn: string | null) => invoke("undo_forget", { turn }).then(refreshKept, refreshKept);
  return (
    <>
      <div class="setting line"><div><div>Keep a copy before a file is changed</div><small>So you can take back what the model did to your files, such as a Word document or a spreadsheet. Copies stay on this PC for 14 days and take up to 500 MB. Files over 100 MB are not copied.</small></div>
        <div class="control"><Switch checked={kept().on} onChange={(on) => invoke("undo_switch", { on }).then(refreshKept, refreshKept)} hideLabel>Keep a copy before a file is changed</Switch></div></div>
      <Show when={kept().size || shown().length} fallback={<div class="note">There are no copies.</div>}>
        <div class="setting"><div>All copies, {mb(kept().size)}</div><div class="control"><Button size="small" onClick={() => forget(null)}>Delete all copies</Button></div></div>
      </Show>
      <Show when={question()}><Asked turns={question()!.turns} /></Show>
      <For each={shown()}>{(k) => (
        <div class="setting"><div><div title={k.files.map((f) => f.path).join("\n")}>{filesOf(k)}</div><small>{[new Date(k.began).toLocaleString(), state.sessions[k.session]?.title ?? "from a deleted chat", k.undone ? "undone" : ""].filter(Boolean).join(" · ")}</small></div>
          <div class="control">
            <Show when={!k.undone && k.files.some((f) => f.kept)}><Button size="small" onClick={() => undoWork([k.turn])}>{k.undoes.length ? "Do again" : "Undo"}</Button></Show>
            <Button size="small" onClick={() => forget(k.turn)}>Delete copy</Button>
          </div></div>
      )}</For>
    </>
  );
}
