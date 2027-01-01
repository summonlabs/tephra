// The scheduled tasks in Settings, and what one of them left for the user in its chat.
import { Button } from "@opencode/ui/button";
import { Switch } from "@opencode/ui/switch";
import { TextInput } from "@opencode/ui/text-input";
import { createMemo, createSignal, For, Show } from "solid-js";
import { Pick } from "./parts";
import { change, settings } from "./settings";
import { Group, Row, Toggle } from "./SettingsPanel";
import { current, isFix, open, sentence, state } from "./store";
import { day, doHeld, drop, heldIn, howWent, letGo, nextOf, put, runNow, type Task, tasks, turn, waits } from "./schedule";
import { whenWords } from "./when";

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
type Kind = "week" | "month" | "date";

function Form(p: { task?: Task; close: () => void }) {
  const t = p.task, w = t?.when;
  const [name, setName] = createSignal(t?.name ?? ""), [what, setWhat] = createSignal(t?.what ?? ""), [times, setTimes] = createSignal((w?.at ?? ["08:00"]).join(", "));
  const [kind, setKind] = createSignal<Kind>(w?.date ? "date" : w?.month ? "month" : "week"), [days, setDays] = createSignal(w?.days?.length ? w.days.map((d) => DAYS[(d + 6) % 7]) : [...DAYS]);
  const [month, setMonth] = createSignal(String(w?.month ?? 1)), [date, setDate] = createSignal(w?.date ?? ""), [folder, setFolder] = createSignal(t?.folder ?? "");
  const [screen, setScreen] = createSignal(t?.screen ?? false), [skip, setSkip] = createSignal(t?.skip ?? false), [wrong, setWrong] = createSignal("");
  const save = async () => {
    try {
      if (kind() === "week" && !days().length) throw "Choose at least one day.";
      const when = { times: times().split(",").map((x) => x.trim()).filter(Boolean), ...(kind() === "date" ? { date: date() || "today" } : kind() === "month" ? { month_day: Number(month()) } : { days: days() }) };
      await put({ name: name(), what: what(), folder: folder(), screen: screen(), skip_if_missed: skip(), ...when }, t?.id);
      p.close();
    } catch (e) { setWrong(sentence(e)); }
  };
  return (
    <div class="card task-form">
      <Row name="Name"><TextInput aria-label="Name of the task" value={name()} onInput={(e) => setName(e.currentTarget.value)} /></Row>
      <label class="task-what">What to do<textarea rows={3} value={what()} onInput={(e) => setWhat(e.currentTarget.value)} /></label>
      <Row name="Time" hint="Several with commas between them."><TextInput aria-label="Times" value={times()} onInput={(e) => setTimes(e.currentTarget.value)} /></Row>
      <Row name="Days"><Pick label="Days" value={kind()} choices={[{ value: "week", label: "Days of the week" }, { value: "month", label: "A day of each month" }, { value: "date", label: "One day only" }]} onPick={(v) => setKind(v as Kind)} />
        <Show when={kind() === "month"}><TextInput aria-label="Day of the month" inputMode="numeric" value={month()} onInput={(e) => setMonth(e.currentTarget.value)} /></Show>
        <Show when={kind() === "date"}><input type="date" aria-label="Date" value={date()} onInput={(e) => setDate(e.currentTarget.value)} /></Show>
      </Row>
      <Show when={kind() === "week"}>
        <div class="task-days"><For each={DAYS}>{(d) => <label><input type="checkbox" checked={days().includes(d)} onChange={(e) => setDays(e.currentTarget.checked ? [...days(), d] : days().filter((x) => x !== d))} />{d}</label>}</For></div>
      </Show>
      <Row name="Folder" hint="The task can change files only here. Empty: a new folder for each run."><TextInput aria-label="Folder" placeholder="D:\Downloads" value={folder()} onInput={(e) => setFolder(e.currentTarget.value)} /></Row>
      <Toggle name="Use the screen" hint="For work in other programs. The task then waits until your mouse and keyboard rest, and Use this PC has to be on." on={screen()} set={setScreen} />
      <Toggle name="Skip missed runs" hint="If Tephra was closed or the PC was asleep at that time, the task waits for its next turn. Turned off, it runs once as soon as it can, up to a day late." on={skip()} set={setSkip} />
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
      <div class="buttons"><Button variant="contrast" onClick={save}>Save</Button><Button onClick={p.close}>Cancel</Button></div>
    </div>
  );
}

function One(p: { id: string }) {
  // One that is being deleted is still drawn for a moment.
  const t = createMemo<Task>((old) => tasks().find((x) => x.id === p.id) ?? old!);
  const [mode, setMode] = createSignal<"" | "change" | "delete" | "runs">(""), [wrong, setWrong] = createSignal("");
  const flip = (on: boolean) => { try { setWrong(""); turn(p.id, on); } catch (e) { setWrong(sentence(e)); } };
  const hint = () => {
    const n = nextOf(t()), r = t().runs[0];
    return [whenWords(t().when), t().on && n ? `Next: ${day(n)}` : "", waits[p.id] ?? "", r ? `Last: ${howWent(r)}` : "Not run yet"].filter(Boolean).join(". ") + ".";
  };
  return (
    <div class="card">
      <Row name={t().name} hint={hint()} line><Switch checked={t().on} onChange={flip} hideLabel>{t().name}</Switch></Row>
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
      <Show when={mode() === "change"} fallback={
        <div class="buttons">
          <Show when={mode() === "delete"} fallback={<>
            <Button size="small" onClick={() => runNow(p.id)}>Run now</Button>
            <Button size="small" onClick={() => setMode("change")}>Change</Button>
            <Show when={t().runs.length}><Button size="small" onClick={() => setMode(mode() === "runs" ? "" : "runs")}>{mode() === "runs" ? "Hide past runs" : "Past runs"}</Button></Show>
            <Button size="small" onClick={() => setMode("delete")}>Delete</Button>
          </>}>
            <Button size="small" variant="danger" onClick={() => drop(p.id)}>Delete</Button><Button size="small" onClick={() => setMode("")}>Keep</Button>
          </Show>
        </div>
      }><Form task={t()} close={() => setMode("")} /></Show>
      <Show when={mode() === "runs"}><For each={t().runs}>{(r) => (
        <Row name={howWent(r)} hint={r.how === "held" ? r.held?.join("; ") : r.said}><Show when={r.chat && state.sessions[r.chat]}><Button size="small" onClick={() => open(r.chat!)}>Open</Button></Show></Row>
      )}</For></Show>
    </div>
  );
}

export function Schedule() {
  const [adding, setAdding] = createSignal(false);
  const now = () => {
    const soon = tasks().map(nextOf).filter((n) => n !== null).sort((a, b) => a - b)[0];
    return !tasks().length ? "None" : soon ? `${tasks().filter((t) => t.on).length} on, next ${day(soon)}` : "All off";
  };
  return (
    <Group name="Scheduled tasks" now={now()}>
      <p class="note">Say or write what you want done and when, such as "every morning at 8, sort my downloads". Tasks run while Tephra is open, one after another, each in a chat of its own. They work in their folder only, and whatever sends, buys, pays or deletes waits for you. A sleeping PC is not woken.</p>
      <Show when={tasks().length && !settings.tray}><div class="card"><Row name="Closing the window ends Tephra" hint="Tasks that are due then wait until you open it again."><Button onClick={() => change("tray", true)}>Close to tray</Button></Row></div></Show>
      <Show when={adding()} fallback={<div class="buttons"><Button onClick={() => setAdding(true)}>Add a task</Button></div>}><Form close={() => setAdding(false)} /></Show>
      <For each={tasks().map((t) => t.id)}>{(id) => <One id={id} />}</For>
    </Group>
  );
}

/** What a task did not do because nobody was there. */
export function Held() {
  const held = () => { const s = current(); 
    // An answer of the user in the chat counts as well as a button.
    return s && !s.turn && !s.checking && s.items.filter((i) => i.type === "userMessage" && !isFix(i)).length < 2 ? heldIn(s.id)?.held : undefined;
  };
  const [wrong, setWrong] = createSignal("");
  return (
    <Show when={held()?.length}>
      <div class="ask">
        <div>{held()!.length === 1 ? "The task left this step for you. Do it now?" : "The task left these steps for you. Do them now?"}</div>
        <pre>{held()!.join("\n")}</pre>
        <Show when={wrong()}><div class="error">{wrong()}</div></Show>
        <div class="buttons">
          <Button variant="contrast" onClick={() => { setWrong(""); doHeld(state.active!).catch((e) => setWrong(sentence(e))); }}>{held()!.length === 1 ? "Do it" : "Do them"}</Button>
          <Button onClick={() => letGo(state.active!)}>Skip</Button>
        </div>
      </div>
    </Show>
  );
}
