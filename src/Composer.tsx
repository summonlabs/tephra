// The message box: text, images, @ files, and Send, Steer, Queue or Stop depending on what is running.
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { createEffect, createMemo, createSignal, For, Index, on, onCleanup, onMount, Show } from "solid-js";
import { fileName } from "./Changes";
import { Button } from "@opencode/ui/button";
import { DockShell, DockTray } from "@opencode/ui/dock-surface";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { Pick, Tool } from "./parts";
import { useFolder } from "./folders";
import { computer, getComputer, switchComputer } from "./computer";
import { Channel, invoke, MIC as HEARS, WEB } from "./bridge";
import { fmtRate } from "./rate";
import { settings } from "./settings";
import { carryOut, MODES, type Offer, offers } from "./slash";
import { VOICE_MODELS, VOICE_SHORT, VOICE_SIZES, type VoiceKind, finish, getVoice, pickCustomVoice, quiet, sendSpoken, setVoicePick, speaking, talk, voice } from "./voice";
import { WakeSign, waitForCall } from "./wake";
import { away, canSee, choose, current, currentModel, enqueue, findFiles, canUndoEdit, clearDraft, dropEdit, isChat, isFix, newSession, type Queued, sentence, state, stop, submit, textOf, undoEdit, unqueue } from "./store";

const LONGEST = 2048;
const TOUCH = matchMedia("(hover: none)").matches;

/** PNG and JPEG go as they are; anything larger or in another format becomes a JPEG every model can read. */
async function readImage(file: File): Promise<string> {
  const picture = await createImageBitmap(file);
  const scale = Math.min(1, LONGEST / Math.max(picture.width, picture.height));
  if (scale === 1 && /^image\/(png|jpeg)$/.test(file.type))
    return new Promise((done, fail) => {
      const r = new FileReader();
      r.onload = () => done(r.result as string);
      r.onerror = () => fail(r.error);
      r.readAsDataURL(file);
    });
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(picture.width * scale);
  canvas.height = Math.round(picture.height * scale);
  const g = canvas.getContext("2d")!;
  g.fillStyle = "#fff";
  g.fillRect(0, 0, canvas.width, canvas.height);
  g.drawImage(picture, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL("image/jpeg", 0.9);
}

export function Composer() {
  const [text, setText] = createSignal("");
  const [images, setImages] = createSignal<string[]>([]);
  const [note, setNote] = createSignal("");
  if (!WEB) {
    // Esc twice in any program stops the model.
    const calls = new Channel<string>();
    calls.onmessage = (what) => { if (what === "stop") stop(); };
    invoke("hotkey_events", { events: calls }).catch((e) => console.warn(e));
    createEffect(() => { invoke("hotkey_works", { on: Object.values(state.sessions).some((s) => s?.turn) }).catch(() => {}); });
  }
  const [files, setFiles] = createSignal<string[] | null>(null);
  const [at, setAt] = createSignal(0);
  let box!: HTMLTextAreaElement;
  let search = 0;

  const busy = () => !!(current()?.turn || current()?.checking);
  const filled = () => !!(text().trim() || images().length);
  const ready = () => state.phase === "ready" && filled() && !speaking();

  const fit = () => { box.style.height = "auto"; box.style.height = `${Math.min(box.scrollHeight, 260)}px`; };
  const fill = (value: string) => { setText(value); box.value = value; fit(); reach(); };
  /** On a phone the cursor would bring up the keyboard, so there the user does that. */
  const reach = () => { if (!TOUCH) box.focus(); };
  const clear = () => { back = 0; setImages([]); setNote(""); setFiles(null); fill(""); };
  const fail = (e: any) => setNote(sentence(e));
  // Commands that start with a slash. Their list closes with Esc until something else is typed.
  const [shut, setShut] = createSignal(false);
  const slash = createMemo<Offer[]>(() => (shut() ? [] : offers(text())));
  createEffect(on(slash, () => setAt(0), { defer: true }));
  const command = (words: string) => {
    if (!carryOut(words, setNote)) return false;
    // Pictures that wait for a message stay.
    back = 0; setNote(""); setFiles(null); fill("");
    return true;
  };
  const take = (o: Offer) => {
    if (o.done) return void command(o.text);
    fill(o.text);
    box.selectionStart = box.selectionEnd = box.value.length;
  };
  const post = () => {
    if (command(text())) return;
    if (state.phase !== "ready" || !filled()) return;
    const words = text(), pictures = images();
    submit(words.trim(), pictures).catch((e) => {
      // Nothing was sent, so what was typed comes back.
      if (!filled()) { setImages(pictures); fill(words); }
      fail(e);
    });
    clear();
  };
  const send = () => { if (!speaking()) post(); };
  // Up and Down in the box go through what was asked in this session before. Whatever was being typed is at the end of it.
  let back = 0, typed = "";
  const asked = () => [...new Set((current()?.items ?? []).filter((i) => i.type === "userMessage" && !isFix(i)).map((i) => textOf(i)).filter(Boolean).reverse())];
  const recall = (step: number) => {
    const all = asked(), to = back + step;
    if (to < 0 || to > all.length) return false;
    if (!back) typed = text();
    back = to;
    fill(to ? all[to - 1] : typed);
    box.selectionStart = box.selectionEnd = box.value.length;
    return true;
  };
  const queue = () => {
    if (command(text())) return;
    if (!ready() || !busy()) return;
    enqueue(text().trim(), images());
    clear();
  };
  const sendNow = (q: Queued) => {
    const { text, images } = q;
    unqueue(current()!.id, q.id);
    submit(text, [...images]).catch(fail);
  };
  const edit = (q: Queued) => {
    if (speaking()) return;
    const { text: words, images: pictures } = q;
    unqueue(current()!.id, q.id);
    setImages([...images(), ...pictures]);
    fill([text(), words].filter(Boolean).join("\n"));
  };

  const add = async (list: Iterable<File>) => {
    const pictures = [...list].filter((f) => f.type.startsWith("image/"));
    if (!pictures.length) return;
    if (!currentModel()?.architecture?.input_modalities?.includes("image")) return void setNote("The loaded model cannot see images.");
    setNote("");
    try {
      const read = await Promise.all(pictures.map(readImage));
      setImages((have) => [...have, ...read]);
    } catch {
      setNote("That image could not be read.");
    }
    box.focus();
  };

  // The @word the caret is in, if any.
  const mention = () => box.value.slice(0, box.selectionStart).match(/(?:^|\s)@([^\s@]*)$/);
  const look = async () => {
    const m = mention(), mine = ++search;
    if (!m || !(current() || state.folder)) return void setFiles(null);
    const found = await findFiles(m[1]).catch(() => []);
    if (mine !== search) return;
    setAt(0);
    setFiles(found);
  };
  const pick = (path: string) => {
    const m = mention();
    if (!m) return;
    const end = box.selectionStart, start = end - m[1].length - 1;
    const word = `${/\s/.test(path) ? `"${path}"` : path} `;
    fill(box.value.slice(0, start) + word + box.value.slice(end));
    box.selectionStart = box.selectionEnd = start + word.length;
    search++;
    setFiles(null);
  };

  /** Marks where the caret is and returns what shows the spoken words there, with a space on either side where one is missing. */
  const begin = () => {
    const { value, selectionStart: from, selectionEnd: to } = box;
    const before = value.slice(0, from), after = value.slice(to);
    return (words: string) => {
      const text = words && `${/\S$/.test(before) ? " " : ""}${words}${/^\S/.test(after) ? " " : ""}`;
      fill(words ? before + text + after : value);
      box.selectionStart = box.selectionEnd = from + text.length;
      if (!after) box.scrollTop = box.scrollHeight;
    };
  };
  const listening = () => voice.stage === "listening";
  const dictating = () => listening() && !voice.free;
  const MIC = <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-linecap="round" aria-hidden="true"><path d="M8 1.5a2.25 2.25 0 0 0-2.25 2.25v3.5a2.25 2.25 0 0 0 4.5 0v-3.5A2.25 2.25 0 0 0 8 1.5M3.5 7.25a4.5 4.5 0 0 0 9 0M8 11.75v2.75" /></svg>;

  const TALK = <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.25" aria-hidden="true"><path d="M2 6.75v2.5M5 4.25v7.5M8 1.75v12.5M11 4.25v7.5M14 6.75v2.5" /></svg>;

  const SCREEN = <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 2.5h11a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1M5.5 14h5M8 11.5V14" /></svg>;

  const keys = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    // While you speak, Enter ends the recording and Esc throws it away. Hands-free, Enter sends at once and the mic stays on.
    if (listening() && (e.key === "Enter" || e.key === "Escape")) { e.preventDefault(); return e.key === "Enter" && voice.free ? sendSpoken() : finish(e.key === "Enter"); }
    const list = files(), found = slash();
    if (found.length) {
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (step) { e.preventDefault(); return void setAt((at() + step + found.length) % found.length); }
      if (e.key === "Escape") { e.preventDefault(); return void setShut(true); }
      if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") { e.preventDefault(); return take(found[at()] ?? found[0]); }
    }
    if (list?.length) {
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (step) { e.preventDefault(); return void setAt((at() + step + list.length) % list.length); }
      if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); return pick(list[at()]); }
    }
    if (!e.shiftKey && !e.ctrlKey && !e.altKey && !speaking() && box.selectionStart === box.selectionEnd) {
      if (e.key === "ArrowUp" && (back || !text()) && !box.value.slice(0, box.selectionStart).includes("\n") && recall(1)) return e.preventDefault();
      if (e.key === "ArrowDown" && back && !box.value.slice(box.selectionStart).includes("\n") && recall(-1)) return e.preventDefault();
    }
    if (e.key === "Escape") return list ? void setFiles(null) : stop();
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(); }
    if (e.key === "Tab" && !e.shiftKey && busy() && filled()) { e.preventDefault(); queue(); }
  };
  const askFolder = async (from: string) => {
    if (WEB) return prompt("A folder on the PC, such as E:\\Projects\\my-app", from)?.trim();
    const dir = await pickFolder({ directory: true, defaultPath: from || undefined });
    return typeof dir === "string" ? dir : undefined;
  };
  const folder = async () => { const dir = await askFolder(state.folder); if (dir !== undefined) newSession(dir); };
  const follow = (path: string | null) => { setNote(""); useFolder(current()!.id, path).catch(fail); };

  onMount(() => {
    const over = (e: DragEvent) => e.preventDefault();
    const drop = (e: DragEvent) => { e.preventDefault(); add(e.dataTransfer?.files ?? []); };
    const shortcut = (e: KeyboardEvent) => {
      const k = e.key.toLowerCase();
      if (!e.ctrlKey || e.shiftKey || e.altKey || !["m", "d", "h", "u"].includes(k)) return;
      e.preventDefault();
      if (e.repeat) return;
      if (k !== "u") { if (HEARS) talk(begin, post, k === "h"); }
      else if (settings.computer || canSee()) switchComputer();
      else setNote("The loaded model cannot see images.");
    };
    addEventListener("keydown", shortcut);
    addEventListener("dragover", over);
    addEventListener("drop", drop);
    onCleanup(() => { removeEventListener("keydown", shortcut); removeEventListener("dragover", over); removeEventListener("drop", drop); });
  });
  waitForCall((head) => talk(begin, post, true, head));
  createEffect(() => { state.active; state.fresh; back = 0; reach(); });
  createEffect(() => { const d = state.draft; if (!d || away.on) return; clearDraft(); setImages([...d.images]); fill(d.text); });

  return (
    <div class="composer">
      <Show when={slash().length}>
        <div class="files-found commands" role="listbox" aria-label="Commands">
          <For each={slash()}>{(o, i) => (
            <div role="option" aria-selected={i() === at()} classList={{ at: i() === at() }} onPointerEnter={() => setAt(i())} onPointerDown={(e) => { e.preventDefault(); take(o); }}>
              <span>{o.title}</span><small>{o.hint}</small>
            </div>
          )}</For>
        </div>
      </Show>
      <Show when={files()}>
        <div class="files-found" role="listbox" aria-label="Files">
          <For each={files()} fallback={<div class="dim">{mention()?.[1] ? "No matching files" : "Type part of a file name"}</div>}>{(path, i) => (
            <div role="option" aria-selected={i() === at()} classList={{ at: i() === at() }} onPointerEnter={() => setAt(i())} onPointerDown={(e) => { e.preventDefault(); pick(path); }}>
              <span>{fileName(path)}</span><small>{path}</small>
            </div>
          )}</For>
        </div>
      </Show>
      <DockShell>
      <Show when={current()?.missing}>{(m) => (
        <div class="went-back no-folder">
          <span title={[current()!.cwd, m().now].filter(Boolean).join("\n")}>{!m().now ? `The folder ${fileName(current()!.cwd)} is not there any more.`
            : fileName(m().now!) === fileName(current()!.cwd) ? `The folder is now at ${m().now}.` : `The folder ${fileName(current()!.cwd)} is now called ${fileName(m().now!)}.`}</span>
          <Show when={m().now}><Button size="small" variant="contrast" onClick={() => follow(null)}>Use it</Button></Show>
          <Button size="small" onClick={async () => { const dir = await askFolder(current()!.cwd); if (dir) follow(dir); }}>Pick a folder</Button>
        </div>
      )}</Show>
      <Show when={canUndoEdit()}>
        <div class="went-back"><span>Editing an earlier message. Sending replaces it and everything after it.</span>
          <span class="sure"><Button size="small" variant="danger" title="Deletes this message and everything after it" onClick={dropEdit}>Delete</Button><Button size="small" title="Leaves the chat as it was" onClick={undoEdit}>Cancel</Button></span></div>
      </Show>
      <Show when={current()?.queue.length}>
        <ul class="queue" aria-label="Queued messages">
          <For each={current()!.queue}>{(q) => (
            <li>
              <span class="dim">Queued</span>
              <button class="words" onClick={() => edit(q)} title="Edit">{q.text || "Image"}</button>
              <Button size="small" onClick={() => sendNow(q)}>{busy() ? "Steer" : "Send"}</Button>
              <Tool icon="close" label="Remove from queue" onClick={() => unqueue(current()!.id, q.id)} />
            </li>
          )}</For>
        </ul>
      </Show>
      <Show when={images().length}>
        <div class="images">
          <For each={images()}>{(url, i) => (
            <button onClick={() => setImages(images().filter((_, n) => n !== i()))} aria-label="Remove image" title="Remove"><img src={url} alt="" /><Icon name="close" /></button>
          )}</For>
        </div>
      </Show>
      <textarea
        ref={box} rows={1} aria-label="Message" readOnly={speaking()}
        placeholder={busy() ? TOUCH ? "Add to the work" : "Enter steers the work, Tab queues for after" : "What should Tephra do?"}
        onInput={(e) => { setShut(false); setText(e.currentTarget.value); back = 0; setNote(""); quiet(); fit(); look(); }}
        onPaste={(e) => { if (e.clipboardData?.files.length) { e.preventDefault(); add(e.clipboardData.files); } }}
        onBlur={() => { search++; setFiles(null); setShut(true); }}
        onFocus={() => setShut(false)}
        onKeyDown={keys}
      />
      <Show when={note() || voice.problem || computer.problem}><div class="note">{note() || voice.problem || computer.problem}</div></Show>
      <div class="go">
        <WakeSign />
        <Show when={voice.stage === "offer"}>
          <Pick up label="Speech model" value={voice.pick} choices={VOICE_MODELS}
            onPick={(v) => (v === "custom" ? pickCustomVoice().catch(() => {}) : setVoicePick(v as VoiceKind))} />
          <Button onClick={() => getVoice(voice.pick)}>Get it</Button>
        </Show>
        <Show when={voice.stage === "download"}><span class="hint">Getting {VOICE_SHORT[voice.downloading || voice.pick] ?? "voice"}: {Math.round(voice.done / 1e6)} of {Math.round((voice.total || VOICE_SIZES[voice.downloading || voice.pick] || VOICE_SIZES.full) / 1e6)} MB{fmtRate(voice.rate) ? ` · ${fmtRate(voice.rate)}` : ""}</span></Show>
        <Show when={computer.stage === "offer"}><span class="hint">Using the PC needs a 79 MB download from NVIDIA, once.</span><Button onClick={getComputer}>Get it</Button></Show>
        <Show when={computer.stage === "download"}><span class="hint">Getting it: {Math.round(computer.done / 1048576)} of {Math.round((computer.total || 82_556_425) / 1048576)} MB{fmtRate(computer.rate) ? ` · ${fmtRate(computer.rate)}` : ""}</span></Show>
        <Show when={listening()}><span class="wave" aria-hidden="true"><Index each={voice.wave}>{(x) => <i style={{ transform: `scaleY(${0.08 + x() * 0.92})` }} />}</Index></span><span class="hint">{voice.free ? "Hands-free: pause to send" : `Listening ${Math.floor(voice.seconds / 60)}:${String(voice.seconds % 60).padStart(2, "0")}`}</span></Show>
        <Show when={voice.stage === "writing"}><span class="hint">Writing it down</span></Show>
        <Show when={WEB}><label class="attach" title="Add images"><input type="file" accept="image/*" multiple onChange={(e) => { add(e.currentTarget.files ?? []); e.currentTarget.value = ""; }} aria-label="Add images" /><Icon name="photo" /></label></Show>
        <Show when={HEARS}><span class="ear" style={{ "--level": `${voice.level}` }}>
          <Show when={dictating()}><i /><i /><i /></Show>
          <IconButton size="large" variant="ghost-muted" class="mic" classList={{ on: dictating() }} icon={MIC} disabled={!!voice.stage && !dictating() && voice.stage !== "offer"}
            onClick={() => talk(begin, post)} aria-label={dictating() ? "Stop and write it down" : "Talk"} aria-pressed={dictating()} title={dictating() ? "Stop and write it down (Enter), or throw it away (Esc)" : "Talk (Ctrl+M or Ctrl+D)"} />
        </span>
        </Show>
        <Show when={HEARS}><Show when={listening() && voice.free} fallback={
          <IconButton size="large" variant="ghost-muted" class="free" icon={TALK} disabled={!!voice.stage && voice.stage !== "offer"}
            onClick={() => talk(begin, post, true)} aria-label="Talk hands-free" title="Talk hands-free (Ctrl+H): the mic stays on and sends when you pause" />
        }>
          <Button class="end" onClick={() => finish()} title="Turn the mic off (Ctrl+H)">End</Button>
        </Show></Show>
        <Show when={busy()} fallback={<IconButton size="large" variant="submit" class="send" icon={<Icon name="arrow-up" />} disabled={!ready()} onClick={send} aria-label="Send" title="Send (Enter)" />}>
          <Show when={filled() && !speaking()} fallback={<IconButton size="large" class="stop" icon={<Icon name="stop" />} onClick={stop} aria-label="Stop" title="Stop (Esc)" />}>
            <Button onClick={queue} title="Tab: send after this finishes">Queue</Button>
            <IconButton size="large" variant="submit" class="send" icon={<Icon name="arrow-up" />} onClick={send} aria-label="Steer" title="Enter: add to the work now" />
          </Show>
        </Show>
      </div>
      </DockShell>
      <DockTray attach="top">
        <Show when={!current()} fallback={<Show when={!isChat(current()!.cwd)}><span class="where" title={current()!.cwd}>{fileName(current()!.cwd)}</span></Show>}>
          <Button variant="ghost" icon="folder" onClick={folder} title={state.folder || "Optional: work in one project"}>{fileName(state.folder) || "Add folder"}</Button>
        </Show>
        <Pick up label="Permissions" value={state.mode} choices={MODES} onPick={(v) => choose("mode", v as any)} />
        <Show when={currentModel()?.reasoning?.supported_efforts?.length}>
          <Pick up label="Reasoning effort" value={state.effort} onPick={(v) => choose("effort", v)}
            choices={currentModel().reasoning.supported_efforts.map((x: string) => ({ value: x, label: `Thinking: ${x}` }))} />
        </Show>
        <Button variant="ghost" class="screen" classList={{ on: settings.computer }} disabled={!settings.computer && !canSee()} aria-pressed={settings.computer} onClick={switchComputer}
          title={!canSee() ? "The loaded model cannot see images" : settings.computer ? "The model can see your screen and use the mouse and keyboard. Click to turn off (Ctrl+U)" : "Let the model see your screen and use the mouse and keyboard (Ctrl+U). In Ask first, Tephra asks before each click and key press"}>
          {SCREEN}{settings.computer ? "Using this PC" : "Use this PC"}
        </Button>
        <span class="model" title={state.model}>{state.model}</span>
      </DockTray>
    </div>
  );
}
