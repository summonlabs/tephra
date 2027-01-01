// The bar above the message box while the user shows a task, and the list of those tasks in Settings.
import { Button } from "@opencode/ui/button";
import { TextInput } from "@opencode/ui/text-input";
import { createSignal, For, onMount, Show } from "solid-js";
import { invoke } from "./bridge";
import { allowWatching, dropWatching, keepWatching, type Lesson, lessons, refreshLessons, removeLesson, renameLesson, restoreLesson, startWatching, watch } from "./lessons";
import { change, settings } from "./settings";
import { Group, Row, Toggle } from "./SettingsPanel";
import { sentence } from "./store";

const steps = (n: number) => `${n} step${n === 1 ? "" : "s"}`;

export function WatchBar() {
  const [note, setNote] = createSignal("");
  const run = (f: () => Promise<unknown>) => { setNote(""); f().catch((e) => setNote(sentence(e))); };
  const words = () => {
    const w = watch()!;
    if (w.state === "asks") return "May Tephra watch while you show it a task? It writes down which buttons you use and what goes into fields, never passwords. All of it stays on this PC.";
    if (w.state === "over") return `${w.why ? `${w.why} ` : ""}${steps(w.steps)} written down.`;
    return w.last ? `Watching, ${steps(w.steps)}. Last: ${w.last}` : "Watching. Do the task now, and press Done at the end, or say it while hands-free is on.";
  };
  return (
    <>
      <Show when={watch()}>
        <div class="own watch" classList={{ asks: watch()!.state === "asks" }} role="status"><span title={words()}>{words()}</span>
          <Show when={watch()!.state === "asks"} fallback={<><Button size="small" onClick={() => run(() => keepWatching())}>{watch()!.state === "over" ? "Keep" : "Done"}</Button><Button size="small" onClick={() => run(dropWatching)}>Throw away</Button></>}>
            <Button size="small" onClick={() => run(allowWatching)}>Allow</Button><Button size="small" onClick={() => run(dropWatching)}>Not now</Button>
          </Show>
        </div>
      </Show>
      <Show when={note()}><div class="own" role="alert"><span>{note()}</span><Button size="small" onClick={() => setNote("")}>OK</Button></div></Show>
    </>
  );
}

export function ShownTasks() {
  const [wrong, setWrong] = createSignal(""), [gone, setGone] = createSignal("");
  const run = (f: () => Promise<unknown>) => { setWrong(""); f().catch((e) => { setWrong(sentence(e)); refreshLessons().catch(() => {}); }); };
  onMount(() => run(refreshLessons));
  const name = (l: Lesson, box: HTMLInputElement) => { const to = box.value.trim(); if (!to || to === l.name) box.value = l.name; else run(() => renameLesson(l.name, to)); };
  return (
    <Group name="Tasks you show Tephra" now={lessons().length ? String(lessons().length) : undefined}>
      <div class="card">
        <Toggle name="Learn tasks by watching me" hint="Say “watch me do this”, do it with your own mouse and keyboard, and say “done”. Later, ask for it by name. A mark stands at the top of the screen for as long as Tephra watches. Passwords are never read, and nothing leaves this PC."
          on={settings.lessons} set={(v) => { change("lessons", v); if (!v && watch()) run(dropWatching); }} />
        <Show when={settings.lessons && !watch()}><Row name="Show a task now"><Button onClick={() => run(() => startWatching())}>Watch me</Button></Row></Show>
        <For each={lessons()}>{(l) => (
          <Row name={l.name} hint={`${steps(l.steps)}, changed ${new Date(l.changed).toLocaleDateString()}`}>
            <TextInput aria-label={`Name of ${l.name}`} maxLength={80} value={l.name} onChange={(e) => name(l, e.currentTarget)} />
            <Button title="Read and change its steps in Notepad" onClick={() => run(() => invoke("lesson_open", { name: l.name }))}>Open</Button>
            <Button onClick={() => run(async () => setGone(await removeLesson(l.name)))}>Delete</Button>
          </Row>
        )}</For>
        <Show when={gone()}><Row name={`${gone()} is deleted`} hint="It is gone for good after a minute."><Button onClick={() => run(async () => { const n = gone(); setGone(""); await restoreLesson(n); })}>Undo</Button></Row></Show>
        <Show when={wrong()}><p class="error">{wrong()}</p></Show>
      </div>
    </Group>
  );
}
