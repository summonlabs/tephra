import { Button } from "@opencode/ui/button";
import { Icon } from "@opencode/ui/icon";
import { Switch } from "@opencode/ui/switch";
import { TextInput } from "@opencode/ui/text-input";
import { invoke, WEB } from "./bridge";
import { createEffect, createMemo, createResource, createSignal, For, Show, type JSX } from "solid-js";
import { Pick, SidePanel } from "./parts";
import { PanelTabs } from "./PanelTabs";
import { drag } from "./drag";
import { CORNERS, BAR, NUMBERS, PRECISION, change, clampTokens, compactLimit, most, settings, VIEWS } from "./settings";
import { compactNow, current, currentModel, idle, restartSoon, sentence, state, useAddress } from "./store";
import { restore } from "./restore";
import { forget, remote, switchPhone, switchRemote } from "./remote";
import { goBack, runUpdate, update } from "./update";
import { VOICE_MODELS, VOICE_NAMES, VOICE_SHORT, VOICE_SIZES, fmtVoiceSize, chooseVoice, getVoice, pickCustomVoice, refreshVoice, removeVoice, voice } from "./voice";
import { fmtRate } from "./rate";
import { getWake, removeWake, WAKE_SIZE, wake } from "./wake";
import { hush, say, SPEAKS, voiceNames } from "./speak";
import { Schedule } from "./Tasks";
import { Copy } from "./chat";
import { ShownTasks } from "./ShownTasks";
import { Copies, copiesNow } from "./Copies";

/** `line` keeps what is set on the right, also beside a long name. */
export const Row = (p: { name: string; hint?: string; line?: boolean; children: JSX.Element }) => (
  <div class="setting" classList={{ line: p.line }}><div><div>{p.name}</div><Show when={p.hint}><small>{p.hint}</small></Show></div><div class="control">{p.children}</div></div>
);
export const Toggle = (p: { name: string; hint?: string; on: boolean; set: (on: boolean) => void }) => (
  <Row line name={p.name} hint={p.hint}><Switch checked={p.on} onChange={p.set} hideLabel>{p.name}</Switch></Row>
);

/** Which rows are open. They stay so while Tephra runs. */
const [opened, setOpened] = createSignal<string[]>([]);
/** One heading as a row that opens. Closed, it says in a few words how things stand. */
export function Group(p: { name: string; now?: string; children: JSX.Element }) {
  const open = () => opened().includes(p.name);
  return (
    <section class="group-row" classList={{ open: open() }}>
      <h3><button aria-expanded={open()} onClick={() => setOpened((o) => (open() ? o.filter((x) => x !== p.name) : [...o, p.name]))}>
        <b>{p.name}</b><Show when={p.now}><small>{p.now}</small></Show><Icon name="chevron-down" />
      </button></h3>
      <Show when={open()}><div class="inside">{p.children}</div></Show>
    </section>
  );
}

/** A number to type. It is taken on Enter or when the box is left, never halfway through typing. */
function NumberBox(p: { label: string; value: number; unit: string; set: (n: number) => void | Promise<void>; typing?: () => void }) {
  let box!: HTMLInputElement;
  // Only a different number may replace what is in the box, so nothing half typed is lost while Codex restarts.
  const value = createMemo(() => p.value);
  createEffect(() => { box.value = value().toLocaleString("en-US"); });
  const take = async () => {
    const n = Number(box.value.replace(/[,\s%]/g, ""));
    if (box.value.trim() && Number.isFinite(n) && n >= 0) {
      // The typed number stays in view while it is saved; the box then shows what was really taken.
      box.value = n.toLocaleString("en-US");
      await p.set(n);
    }
    box.value = p.value.toLocaleString("en-US");
  };
  return <label class="number"><TextInput ref={box} numeric inputMode="decimal" aria-label={p.label} onInput={() => p.typing?.()} onChange={take} />{p.unit}</label>;
}

function Compaction() {
  const context = () => currentModel()?.context_length ?? 0;
  const tokens = () => compactLimit(context()) ?? most(context());
  const percent = () => Math.round((tokens() / context()) * 1000) / 10;
  const take = (by: "percent" | "tokens", n: number) => {
    // Kept within what the loaded model allows, so the boxes never show a number that is not used.
    const t = clampTokens(by === "percent" ? (context() * n) / 100 : n, context());
    change({ compactBy: by, compactAt: by === "tokens" ? t : Math.round((t / context()) * 1000) / 10 });
    restartSoon();
  };
  return (
    <Group name="Compaction" now={context() ? `At ${tokens().toLocaleString("en-US")} tokens` : undefined}>
      <Show when={context()} fallback={<p class="note">Load a model in Basalt to set this.</p>}>
        <p class="note">When a chat reaches this size, Codex sums it up to make room.</p>
        <div class="pair">
          <NumberBox label="Compact at percent of context" value={percent()} unit="%" set={(n) => take("percent", n)} />
          <NumberBox label="Compact at tokens" value={tokens()} unit={`of ${context().toLocaleString("en-US")} tokens`} set={(n) => take("tokens", n)} />
        </div>
        <div class="limit-bar" aria-hidden="true"><div style={{ width: `${percent()}%` }} /><span style={{ left: `${percent()}%` }} /></div>
        <div class="buttons">
          <Button disabled={!settings.compactBy} onClick={() => { change({ compactBy: "", compactAt: 0 }); restartSoon(); }}>Default</Button>
          <Button disabled={!current()?.items.length || !!current()?.turn || !!current()?.checking} onClick={compactNow}>Compact now</Button>
        </div>
        <Show when={state.restart && !idle()}><p class="note">This applies when the current work finishes.</p></Show>
      </Show>
    </Group>
  );
}

/** Each model has its own length in its own config. Basalt reads it only when that model starts, so a new one waits until then. */
function ContextLength() {
  type Length = { id: string; tokens: number | null; runs: boolean };
  const id = () => currentModel()?.id;
  const [all, { mutate }] = createResource(id, (id) => invoke<Length[]>("basalt_contexts", { id }));
  const [wrong, setWrong] = createSignal("");
  const now = () => currentModel()!.context_length ?? 0;
  const list = () => (all.error ? [] : all() ?? []);
  const set = async (id: string, tokens: number) => {
    setWrong("");
    // Lengths Basalt could not use are not taken; the box goes back to the one it had.
    if (tokens < 8192 || tokens > 1_048_576) return;
    try {
      await invoke("set_basalt_context", { id, tokens: Math.round(tokens) });
      mutate(list().map((m) => (m.id === id ? { ...m, tokens: Math.round(tokens) } : m)));
    } catch (e) {
      setWrong(sentence(e));
    }
  };
  const hint = (m: Length) => m.runs
    ? m.tokens && m.tokens !== now() ? `Running with ${now().toLocaleString("en-US")} until Basalt restarts` : "Running now"
    : m.tokens ? undefined : "Basalt chooses";
  return (
    <Show when={id()}>
      <Row name="Context length" hint={all.error ? sentence(all.error) : "Each model has its own. Basalt uses it when that model starts."}>
        <Show when={all.error}><span>{now().toLocaleString("en-US")} tokens</span></Show>
      </Row>
      <For each={list().map((m) => m.id)}>{(id) => {
        const m = () => list().find((m) => m.id === id) ?? { id, tokens: null, runs: false };
        return <Row line name={id} hint={hint(m())}><NumberBox label={`Context length of ${id}`} value={m().tokens ?? (m().runs ? now() : 0)} unit="tokens" set={(n) => set(id, n)} typing={() => setWrong("")} /></Row>;
      }}</For>
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
    </Show>
  );
}

/** Apps that run as administrator take clicks and keys only from a Tephra that does too. */
function Admin(p: { on: boolean }) {
  const [wrong, setWrong] = createSignal("");
  const set = (on: boolean) => {
    if (!idle()) return void setWrong("Tephra has to start again for this. Wait until the current work is finished, or stop it.");
    setWrong("");
    invoke("set_admin", { on }).catch((e) => setWrong(sentence(e)));
  };
  return (
    <>
      <Toggle name="Run as administrator" hint="Lets the model use apps that run as administrator. Its commands get those rights too. Tephra will restart after turning this on." on={p.on} set={set} />
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
    </>
  );
}

function Remote() {
  return (
    <Group name="In the browser and on your phone" now={!settings.remote ? "Off" : !settings.phone ? "This PC" : settings.devices.length ? `${settings.devices.length} linked` : "Phone on"}>
      <div class="card">
        <Toggle name="Use in the browser" hint="Use Tephra from a web page or a script on this PC." on={settings.remote} set={switchRemote} />
        <Show when={remote.error}><p class="error">{remote.error}</p></Show>
        <Show when={remote.link}><div class="link"><code>{remote.link}</code><Copy text={() => remote.link} label="Copy the address" /></div></Show>
        <Show when={settings.remote}>
          <Toggle name="Use on your phone" hint="For devices on your home network that you link, one by one." on={settings.phone} set={switchPhone} />
          <Show when={remote.phone}>
            <div class="link"><code>{remote.phone}</code><Copy text={() => remote.phone} label="Copy the phone's address" /></div>
            <p class="note">{remote.asking ? "Making Windows let phones in. Say yes if it asks." : "Open it on the phone, on the same Wi-Fi. It shows a number to type here."}</p>
          </Show>
          <For each={settings.devices}>{(d) => <Row name={d.name} hint={`Linked ${new Date(d.since).toLocaleDateString()}`}><Button onClick={() => forget(d.id)}>Remove</Button></Row>}</For>
        </Show>
      </div>
    </Group>
  );
}

function Restore() {
  const [sure, setSure] = createSignal(false), [wrong, setWrong] = createSignal("");
  const go = () => { setSure(false); setWrong(""); restore().catch((e) => setWrong(sentence(e))); };
  return (
    <Group name="Start over">
      <div class="card">
        <Row name="Original settings" hint={WEB ? "Puts the look of Tephra on this device back to how it was at first. The PC's settings stay as they are."
          : "Puts everything here back to how it was when you first opened Tephra. Your chats and scheduled tasks stay. Linked devices are removed, and Tephra restarts if it runs as administrator."}>
          <Show when={sure()} fallback={<Button onClick={() => setSure(true)}>Restore</Button>}>
            <Button variant="danger" onClick={go}>Restore</Button><Button onClick={() => setSure(false)}>Cancel</Button>
          </Show>
        </Row>
        <Show when={wrong()}><p class="error">{wrong()}</p></Show>
      </div>
    </Group>
  );
}

function Slide(p: { name: string; hint?: string; value: number; unit: string; min: number; max: number; step?: number; set: (n: number) => void }) {
  const take = (n: number) => p.set(Math.round(Math.min(p.max, Math.max(p.min, n))));
  return (
    <Row name={p.name} hint={p.hint}>
      <input type="range" aria-label={p.name} min={p.min} max={p.max} step={p.step ?? 1} value={p.value} style={{ "--at": `${((p.value - p.min) / (p.max - p.min)) * 100}%` }} onInput={(e) => take(+e.currentTarget.value)} />
      <NumberBox label={`${p.name} value`} value={p.value} unit={p.unit} set={take} />
    </Row>
  );
}

/** The model's own mouse and its cursor. */
function OwnMouse() {
  const p = () => settings.pointer;
  const Color = (c: { name: string; key: "color" | "outline" }) => (
    <Row name={c.name}><input type="color" class="color" aria-label={c.name} value={p()[c.key]} onInput={(e) => change("pointer", c.key, e.currentTarget.value)} /></Row>
  );
  return (
    <div class="card">
      <Toggle name="Wait before Send and Delete" hint="A click or key that cannot be taken back is shown first and waits 2.5 seconds. Say stop or press Esc to keep it from happening. Not in games." on={p().careful} set={(v) => change("pointer", "careful", v)} />
      <Toggle name="Glowing edge around the monitor" hint="Around the monitor the model works on, for as long as it works, and for a moment when you say which monitor it should use. In the cursor's color." on={p().border} set={(v) => change("pointer", "border", v)} />
      <Toggle name="A mouse of its own" hint="The model works in one window, also behind others, and you keep your mouse and keyboard. Off, it uses yours." on={p().own} set={(v) => change("pointer", "own", v)} />
      <Show when={p().own}>
        <Toggle name="Keep working when minimized" hint="Minimize the window it works in, and it works on unseen. Its dialogs, such as Save as, stay hidden too. Click it in the taskbar to bring it back. Off, it waits until the window is open again." on={p().unseen} set={(v) => change("pointer", "unseen", v)} />
        <Toggle name="Share my mouse" hint="For playing or working in the same window together. While that window is in front and your hand is still, the model clicks with your mouse and puts it back. Drawing in some programs, such as Paint, needs this. Off, your mouse is never moved." on={p().share} set={(v) => change("pointer", "share", v)} />
        <Toggle name="Show its cursor in apps" hint="Where the model is in its window. Off, it works just the same and nothing is drawn." on={p().show} set={(v) => change("pointer", "show", v)} />
        <Show when={p().show}>
          <Color name="Cursor color" key="color" />
          <Color name="Outline" key="outline" />
          <Row name="Name" hint="Leave it empty for no name."><TextInput aria-label="Name on the cursor" maxLength={24} value={p().name} onChange={(e) => change("pointer", "name", e.currentTarget.value)} /></Row>
          <Slide name="Cursor size" value={p().size} unit="%" min={50} max={300} step={10} set={(n) => change("pointer", "size", n)} />
          <Toggle name="Show it in games too" hint="Most games draw a cursor themselves." on={p().games} set={(v) => change("pointer", "games", v)} />
          <Row name="Regular cursor"><Button onClick={() => change("pointer", { color: "#ff6a2b", outline: "#ffffff", name: "Tephra", size: 100, games: false })}>Reset</Button></Row>
        </Show>
      </Show>
    </div>
  );
}

/** The numbers in a corner of the screen. */
function OnScreen() {
  const [screens] = createResource(() => invoke<number[][]>("readout_screens").catch(() => []));
  const move = (from: number, to: number) => { const order = [...settings.readout.order]; order.splice(to, 0, ...order.splice(from, 1)); change("readout", "order", order); };
  const choices = () => [
    { value: "used", label: "The one in use" }, { value: "all", label: "All" },
    ...((screens() ?? []).length > 1 ? screens()! : []).map(([, , w, h], n) => ({ value: String(n + 1), label: `Screen ${n + 1}, ${w} x ${h}` })),
  ];
  return (
    <Group name="On-screen numbers" now={settings.readout.on ? CORNERS.find((c) => c.value === settings.readout.corner)?.label : "Off"}>
      <div class="card">
        <Toggle name="Show over other programs" hint="What Basalt is doing, its speed, cache, context and prefill in a corner, like a frame counter. Clicks go through it." on={settings.readout.on} set={(v) => change("readout", "on", v)} />
        <Show when={settings.readout.on}>
          <Row name="Position"><Pick label="Position" value={settings.readout.corner} choices={CORNERS} onPick={(v) => change("readout", "corner", v)} /></Row>
          <Row name="Screen"><Pick label="Screen" value={settings.readout.screen} choices={choices()} onPick={(v) => change("readout", "screen", v)} /></Row>
          <Toggle name="Hide while Tephra is in front" hint="Tephra shows these numbers at the bottom left itself." on={settings.readout.aside} set={(v) => change("readout", "aside", v)} />
          <Toggle name="Show in recordings" hint="For demos: recordings and screenshots then show the numbers and the chat. The model sees them too while it uses this PC." on={settings.readout.recorded} set={(v) => change("readout", "recorded", v)} />
          <Row name="Percent precision" hint="Decimals for cache, prefill and drafts, here and at the bottom of Tephra."><Pick label="Percent precision" value={String(settings.precision)} choices={[...PRECISION]} onPick={(v) => change("precision", +v as 0 | 1 | 2)} /></Row>
          <Row name="Columns" hint="How many numbers stand side by side."><Pick label="Columns" value={String(settings.readout.columns)} choices={[1, 2, 3, 4, 6].map((n) => ({ value: String(n), label: String(n) }))} onPick={(v) => change("readout", "columns", +v)} /></Row>
          <Row name="Numbers" hint="Drag to change the order.">
            <ul class="arrange" aria-label="Numbers on the screen">
              <For each={settings.readout.order}>{(id) => (
                <li onPointerDown={(e) => drag(e, e.currentTarget, [...e.currentTarget.parentElement!.querySelectorAll<HTMLElement>("li")], move)}>
                  <Icon name="outline-dots" /><span>{NUMBERS[id]}</span>
                  <Switch checked={!settings.readout.off.includes(id)} onChange={(v) => change("readout", "off", v ? settings.readout.off.filter((x: string) => x !== id) : [...settings.readout.off, id])} hideLabel>{NUMBERS[id]}</Switch>
                </li>
              )}</For>
            </ul>
          </Row>
        </Show>
      </div>
      <Show when={settings.readout.on}>
        <div class="card">
          <Toggle name="Chat on the screen" hint="What you say and what the model does, in as much detail as the chat, see-through, next to the numbers. Clicks go through it." on={settings.readout.feed} set={(v) => change("readout", "feed", v)} />
          <Show when={settings.readout.feed}>
            <Row name="Place"><Pick label="Place of the chat" value={settings.readout.place || (settings.readout.corner.startsWith("bottom") ? "above" : "below")}
              choices={["above", "below", "left", "right"].map((v) => ({ value: v, label: { above: "Above the numbers", below: "Below the numbers", left: "Left of the numbers", right: "Right of the numbers" }[v]! }))} onPick={(v) => change("readout", "place", v as any)} /></Row>
            <Slide name="Chat width" value={settings.readout.wide} unit="px" min={160} max={1600} step={10} set={(n) => change("readout", "wide", n)} />
            <Slide name="Chat height" value={settings.readout.high} unit="px" min={60} max={1040} step={10} set={(n) => change("readout", "high", n)} />
            <Slide name="Chat text size" value={settings.readout.size} unit="%" min={50} max={200} step={5} set={(n) => change("readout", "size", n)} />
            <Slide name="Chat background" hint="0% is clear, 100% is black." value={settings.readout.shade} unit="%" min={0} max={100} step={5} set={(n) => change("readout", "shade", n)} />
            <Row name="Regular size"><Button onClick={() => change("readout", { wide: 420, high: 260, size: 100, shade: 60 })}>Reset</Button></Row>
          </Show>
        </div>
      </Show>
    </Group>
  );
}

/** Local speech-to-text model selection, download, removal, and custom GGUF/BIN picker. */
function Voice() {
  const [error, setError] = createSignal("");
  createEffect(() => { if (!WEB) refreshVoice(); });
  const info = () => voice.info;
  const active = () => info()?.active ?? "q5";
  const label = () => {
    const a = active();
    if (a === "q5") return "Transcribe 2 (Q5)";
    if (a === "nano") return "Nano";
    if (a === "custom") return info()?.custom_label || "Custom";
    return "Transcribe 2 (Q8)";
  };
  const pickCustom = async () => {
    setError("");
    try { await pickCustomVoice(); } catch (e) { setError(sentence(e)); }
  };
  const onPick = async (v: string) => {
    setError("");
    if (v === "custom") return pickCustom();
    try { await chooseVoice(v); } catch (e) { setError(sentence(e)); }
  };
  const extras = () => (info()?.installed ?? []).filter((id) => id !== active());
  const activeSize = () => VOICE_SIZES[active()] ?? VOICE_SIZES.q5;
  return (
    <Group name="Voice" now={label()}>
      <div class="card">
        <Row name="Speech model" hint="Cohere Transcribe 2. Runs on the processor, so your GPU stays free for Basalt.">
          <Pick label="Speech model" value={active()} choices={VOICE_MODELS} disabled={voice.stage === "download"} onPick={onPick} />
        </Row>
        <Show when={voice.stage === "download"}>
          <Row name={`Getting ${VOICE_SHORT[voice.downloading || active()] ?? "model"}: ${Math.round(voice.done / 1e6)} of ${Math.round((voice.total || VOICE_SIZES[voice.downloading || active()] || VOICE_SIZES.full) / 1e6)} MB${fmtRate(voice.rate) ? ` · ${fmtRate(voice.rate)}` : ""}`}><span /></Row>
        </Show>
        <Show when={voice.stage !== "download"}>
          <Show when={active() === "custom"} fallback={
            <Show when={info()?.installed.includes(active())} fallback={
              <Row name="Not downloaded"><Button variant="contrast" onClick={() => { setError(""); getVoice(active()); }}>Download ({fmtVoiceSize(activeSize())})</Button></Row>
            }>
              <Row name={`${VOICE_SHORT[active()] ?? "Model"} installed`}><span /></Row>
            </Show>
          }>
            <Row name={info()?.custom_label || "No file chosen"} hint={info()?.custom_path || undefined}>
              <Button onClick={pickCustom}>Choose file…</Button>
            </Row>
          </Show>
        </Show>
        <For each={extras()}>{(id) => (
          <Row name={VOICE_NAMES[id] ?? id} hint="Also saved on disk.">
            <Button onClick={() => removeVoice(id).catch((e) => setError(sentence(e)))}>Remove</Button>
          </Row>
        )}</For>
        <Show when={wake.here} fallback={
          <Row name="Start by voice" hint="Say “Tephra” or “Hey Tephra” instead of pressing Ctrl+H. Needs a small speech model, once.">
            <Button disabled={wake.getting} onClick={getWake}>{wake.getting ? `Getting it: ${Math.round(wake.done / 1e6)} of ${Math.round(WAKE_SIZE / 1e6)} MB` : `Download (${fmtVoiceSize(WAKE_SIZE)})`}</Button>
          </Row>
        }>
          <Toggle name="Start by voice" hint="Say “Tephra” or “Hey Tephra” and go on talking. The microphone stays on for that. Sound is read on the processor of this PC, and none of it is kept or sent." on={settings.wake.on} set={(v) => change("wake", "on", v)} />
          <Show when={settings.wake.on && !info()?.ready}><p class="error">It starts once the speech model above is downloaded.</p></Show>
          <For each={wake.by}>{(name) => (
            <Row name={`Paused: ${name} is using the microphone`} hint="If that is no call, such as a program that filters noise, Tephra can listen beside it."><Button onClick={() => change("wake", "beside", (all: string[]) => [...all, name])}>Listen anyway</Button></Row>
          )}</For>
          <For each={settings.wake.beside}>{(name) => <Row name={`Listens beside ${name}`}><Button onClick={() => change("wake", "beside", (all: string[]) => all.filter((n) => n !== name))}>Remove</Button></Row>}</For>
          <Show when={!settings.wake.on}><Row name="Start by voice: the small model" hint="Saved on disk."><Button onClick={removeWake}>Remove</Button></Row></Show>
        </Show>
        <Show when={wake.problem}><p class="error">{wake.problem}</p></Show>
        <Show when={SPEAKS}>
          <Toggle name="Talk back" hint="Hands-free, reads answers aloud. Say something and it stops." on={settings.speak.on} set={(v) => { change("speak", "on", v); if (v) say("I will read my answers to you like this."); else hush(); }} />
          <Show when={settings.speak.on && voiceNames().length > 1}>
            <Row name="Voice"><Pick label="Voice" value={settings.speak.voice} choices={[{ value: "", label: "Windows' own choice" }, ...voiceNames().map((value) => ({ value, label: value.replace(/^Microsoft /, "").replace(/ - .*/, "") }))]} onPick={(v) => { change("speak", "voice", v); hush(); say("This is how I sound."); }} /></Row>
          </Show>
        </Show>
        <Show when={error()}><p class="error">{error()}</p></Show>
      </div>
    </Group>
  );
}

export function SettingsPanel() {
  const [admin] = createResource(() => !WEB, () => invoke<boolean>("admin").catch(() => false));
  const [wrong, setWrong] = createSignal("");
  const address = async (url: string) => {
    try { await useAddress(url); setWrong(""); } catch (e) { setWrong(sentence(e)); }
  };
  return (
    <SidePanel label="Settings" head={<PanelTabs />}>
      <div class="files settings">
        <Group name="Chat" now={VIEWS.find((v) => v.value === settings.view)?.label}>
          <div class="card">
          <Row name="View" hint={VIEWS.find((v) => v.value === settings.view)?.hint}><Pick label="Chat view" value={settings.view} choices={VIEWS} onPick={(v) => change("view", v)} /></Row>
          <Toggle name="Open the last chat" hint="At launch, instead of the start screen." on={settings.reopen} set={(v) => change("reopen", v)} />
          <Toggle name="Checker" hint="After work that changed something, the model checks it once more, in a chat of its own." on={settings.checker} set={(v) => change("checker", v)} />
          <Toggle name="Continue interrupted jobs" hint="If Basalt or Codex stops in the middle of a job with a task list, Tephra goes on with the job by itself after 30 seconds. After a restart of Tephra it waits until you press Continue." on={settings.carryOn} set={(v) => change("carryOn", v)} />
          </div>
        </Group>
        <Show when={!WEB}><Schedule /></Show>
        <Compaction />
        <Show when={!WEB}><Group name="Use this PC" now={admin() ? "As administrator" : "Not as administrator"}>
          <div class="card"><Admin on={!!admin()} /></div>
          <OwnMouse />
        </Group></Show>
        <Show when={!WEB}><ShownTasks /></Show>
        <Show when={!WEB}><Group name="Undo file changes" now={copiesNow()}><div class="card"><Copies /></div></Group></Show>
        <Show when={!WEB}><Group name="Window" now={settings.tray ? "Closes to tray" : undefined}>
          <div class="card"><Toggle name="Close to tray" hint="Closing the window leaves Tephra running beside the clock, so work goes on and your phone stays connected. Right-click its icon there to quit." on={settings.tray} set={(v) => change("tray", v)} /></div>
        </Group></Show>
        <Show when={!WEB}><OnScreen /></Show>
        <Show when={!WEB}><Voice /></Show>
        <Show when={!WEB}><Remote /></Show>
        <Group name="Numbers at the bottom" now={`${BAR.filter((b) => settings.bar[b.value]).length} of ${BAR.length}`}>
          <div class="card">
          <For each={BAR}>{(b) => <Toggle name={b.label} on={settings.bar[b.value]} set={(v) => change("bar", b.value, v)} />}</For>
          <Row name="Percent precision"><Pick label="Percent precision" value={String(settings.precision)} choices={[...PRECISION]} onPick={(v) => change("precision", +v as 0 | 1 | 2)} /></Row>
          </div>
        </Group>
        <Group name="Look">
          <div class="card">
          <Row name="Start screen brightness"><input type="range" aria-label="Background brightness" min="0" max="100" value={settings.brightness} style={{ "--at": `${settings.brightness}%` }} onInput={(e) => change("brightness", +e.currentTarget.value)} /><NumberBox label="Background brightness percent" value={settings.brightness} unit="%" set={(n) => change("brightness", Math.round(Math.min(100, n)))} /></Row>
          <Row name="Text size"><NumberBox label="Text size" value={settings.zoom} unit="%" set={(n) => change("zoom", Math.round(Math.min(200, Math.max(70, n))))} /></Row>
          </div>
        </Group>
        <Group name="Basalt" now={wrong() ? "Address not taken" : settings.address || "This PC"}>
          <div class="card">
          <Row name="Address"><TextInput class="address" aria-label="Basalt address" placeholder="http://127.0.0.1:8080" value={settings.address} onChange={(e) => address(e.currentTarget.value)} /></Row>
          <Show when={wrong()}><p class="error">{wrong()}</p></Show>
          <ContextLength />
          </div>
        </Group>
        <Group name="Codex" now={update.step === "offer" ? `${update.latest} is out` : update.version ?? undefined}>
          <div class="card">
          <Row name={update.version ? `Version ${update.version}` : "Not installed"} hint={update.step === "offer" ? `${update.latest} is out.` : undefined}>
            <Show when={update.step === "offer"}><Button variant="contrast" onClick={runUpdate}>{update.version ? "Update" : "Get it"}</Button></Show>
            <Show when={update.canGoBack}><Button onClick={goBack}>Go back</Button></Show>
          </Row>
          </div>
        </Group>
        <Restore />
      </div>
    </SidePanel>
  );
}
