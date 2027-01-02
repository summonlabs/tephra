// The message box: text, images, @ files, and Send, Steer, Queue or Stop depending on what is running.
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { createEffect, createMemo, createSignal, For, Index, on, onCleanup, onMount, Show } from "solid-js";
import { fileName } from "./Changes";
import { Button } from "@opencode/ui/button";
import { DockShell, DockTray } from "@opencode/ui/dock-surface";
import { Icon } from "@opencode/ui/icon";
import { IconButton } from "@opencode/ui/icon-button";
import { type Attached, discard, type Given, given, keepCopy, MOST, single } from "./attach";
import { createStore } from "solid-js/store";
import { FileName, Pick, Tool } from "./parts";
import { useFolder } from "./folders";
import { computer, getComputer, switchComputer } from "./computer";
import { Channel, invoke, MIC as HEARS, WEB } from "./bridge";
import { fmtRate } from "./rate";
import { settings } from "./settings";
import { carryOut, MODES, type Offer, offers } from "./slash";
import { VOICE_MODELS, VOICE_SHORT, VOICE_SIZES, type VoiceKind, finish, getVoice, pickCustomVoice, quiet, sendSpoken, setVoicePick, speaking, talk, voice } from "./voice";
import { WakeSign, waitForCall } from "./wake";
import { away, canSee, choose, current, currentModel, enqueue, findFiles, canUndoEdit, clearDraft, dropEdit, isChat, isFix, newSession, type Queued, saidIn, sentence, state, stop, submit, undoEdit, unqueue } from "./store";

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
  /** Other files, each with how much of it is copied, until all of it is. */
  const [attached, setAttached] = createStore<(Attached & { key: number; part?: number })[]>([]);
  const copying = () => attached.find((f) => f.part !== undefined);
  let made = 0;
  const hold = (files: Attached[]) => setAttached((have) => [...have, ...files.map((f) => ({ ...f, key: ++made }))]);
  const held = (): Attached[] => attached.map(({ id, name, about, path }) => ({ id, name, about, path }));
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
  /** The list above the box is as high as there is room, and the keys scroll it along. */
  const room = (e: HTMLElement) => queueMicrotask(() => { if (e.isConnected) e.style.setProperty("--room", `${e.parentElement!.getBoundingClientRect().top - e.closest("main")!.getBoundingClientRect().top - 14}px`); });
  const go = (n: number) => { setAt(n); document.querySelector(".files-found .at")?.scrollIntoView({ block: "nearest" }); };
  let box!: HTMLTextAreaElement;
  let search = 0;

  const busy = () => !!(current()?.turn || current()?.checking);
  const filled = () => !!(text().trim() || images().length || attached.length);
  const ready = () => state.phase === "ready" && filled() && !copying() && !speaking();
  /** A message waits for its files, and says so. */
  const early = () => { const f = copying(); if (f) setNote(`${f.name} is still being copied. Send it when that is done.`); return !!f; };

  const fit = () => { box.style.height = "auto"; box.style.height = `${Math.min(box.scrollHeight, 260)}px`; };
  const fill = (value: string) => { setText(value); box.value = value; fit(); reach(); };
  /** On a phone the cursor would bring up the keyboard, so there the user does that. */
  const reach = () => { if (!TOUCH) box.focus(); };
  const clear = () => { back = 0; setImages([]); setAttached([]); setNote(""); setFiles(null); fill(""); };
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
    if (state.phase !== "ready" || !filled() || early()) return;
    const words = text(), pictures = images(), others = held();
    submit(words.trim(), pictures, others).catch((e) => {
      // Nothing was sent, so what was typed comes back.
      if (!filled()) { setImages(pictures); hold(others); fill(words); }
      fail(e);
    });
    clear();
  };
  const send = () => { if (!speaking()) post(); };
  // Up and Down in the box go through what was asked in this session before. Whatever was being typed is at the end of it.
  let back = 0, typed = "";
  const asked = () => [...new Set((current()?.items ?? []).filter((i) => i.type === "userMessage" && !isFix(i)).map((i) => saidIn(i).words).filter(Boolean).reverse())];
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
    if (early() || !ready() || !busy()) return;
    enqueue(text().trim(), images(), held());
    clear();
  };
  const sendNow = (q: Queued) => {
    const { text, images } = q, files = q.files.map((f) => ({ ...f }));
    unqueue(current()!.id, q.id);
    // What could not be sent waits again, or it would be lost.
    submit(text, [...images], files).catch((e) => { enqueue(text, [...images], files); fail(e); });
  };
  const edit = (q: Queued) => {
    if (speaking()) return;
    const { text: words, images: pictures } = q;
    hold(q.files);
    unqueue(current()!.id, q.id);
    setImages([...images(), ...pictures]);
    fill([text(), words].filter(Boolean).join("\n"));
  };

  const unhold = (key: number) => { const f = attached.find((x) => x.key === key); if (f) discard({ ...f }); setAttached((have) => have.filter((x) => x.key !== key)); };
  /** Pictures go to the model as such. Everything else, and a picture that it cannot see or that cannot be read, goes as a file. */
  const add = async (list: Given[]) => {
    if (!list.length) return;
    setNote("");
    reach();
    const read = await Promise.all(list.map((g) => (canSee() && !g.folder && g.files[0].file.type.startsWith("image/") ? readImage(g.files[0].file).catch(() => "") : "")));
    setImages((have) => [...have, ...read.filter(Boolean)]);
    const others = list.filter((_, n) => !read[n]), fit = others.slice(0, Math.max(0, MOST - attached.length)).map((g) => ({ g, key: ++made }));
    const wrong = others.length > fit.length ? [`One message takes up to ${MOST} files, so ${others.length - fit.length} were left out. A folder counts as one.`] : [];
    setAttached((have) => [...have, ...fit.map(({ g, key }) => ({ id: "", name: g.name, about: g.folder ? "folder" : "", key, part: 0 }))]);
    const there = (key: number) => attached.some((x) => x.key === key);
    for (const { g, key } of fit) {
      if (!there(key)) continue;
      try {
        const got = await keepCopy(g, (part) => { setAttached((x) => x.key === key, "part", part); return there(key); });
        if (got && there(key)) setAttached((x) => x.key === key, { ...got, part: undefined }); else if (got) discard(got);
      } catch (e) {
        wrong.push(String((e as any)?.message ?? e)); // as it is, or a file name at its start would get a capital
        setAttached((have) => have.filter((x) => x.key !== key));
      }
      if (wrong.length) setNote(wrong.join(" "));
    }
    if (wrong.length) setNote(wrong.join(" ")); else if (note().includes("still being copied")) setNote("");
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
      if (step) { e.preventDefault(); return void go((at() + step + found.length) % found.length); }
      if (e.key === "Escape") { e.preventDefault(); return void setShut(true); }
      if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") { e.preventDefault(); return take(found[at()] ?? found[0]); }
    }
    if (list?.length) {
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (step) { e.preventDefault(); return void go((at() + step + list.length) % list.length); }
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

  const [over, setOver] = createSignal(false);
  onMount(() => {
    const over = (e: DragEvent) => { e.preventDefault(); setOver(!!e.dataTransfer?.types.includes("Files")); };
    const out = (e: DragEvent) => { if (!e.relatedTarget) setOver(false); };
    const drop = (e: DragEvent) => { e.preventDefault(); setOver(false); given(e.dataTransfer).then(add); };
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
    addEventListener("dragleave", out);
    addEventListener("drop", drop);
    onCleanup(() => { removeEventListener("keydown", shortcut); removeEventListener("dragover", over); removeEventListener("dragleave", out); removeEventListener("drop", drop); });
  });
  waitForCall((head) => talk(begin, post, true, head));
  createEffect(() => { state.active; state.fresh; back = 0; reach(); });
  createEffect(() => { const d = state.draft; if (!d || away.on) return; clearDraft(); for (const f of held()) discard(f); setImages([...d.images]); setAttached([]); hold(d.files ?? []); fill(d.text); });

  return (
    <div class="composer" classList={{ over: over() }}>
      <Show when={slash().length}>
        <div ref={room} class="files-found commands" role="listbox" aria-label="Commands">
          <For each={slash()}>{(o, i) => (
            <div role="option" aria-selected={i() === at()} classList={{ at: i() === at() }} onPointerEnter={() => setAt(i())} onPointerDown={(e) => { e.preventDefault(); take(o); }}>
              <span>{o.title}</span><small>{o.hint}</small>
            </div>
          )}</For>
        </div>
      </Show>
      <Show when={files()}>
        <div ref={room} class="files-found" role="listbox" aria-label="Files">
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
              <button class="words" onClick={() => edit(q)} title={["Edit", ...q.files.map((f) => f.name)].join("\n")}>{[q.text, ...q.files.map((f) => f.name)].filter(Boolean).join(" · ") || "Image"}</button>
              <Button size="small" onClick={() => sendNow(q)}>{busy() ? "Send now" : "Send"}</Button>
              <Tool icon="close" label="Remove from queue" onClick={() => { for (const f of q.files) discard(f); unqueue(current()!.id, q.id); }} />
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
      <Show when={attached.length}>
        <ul class="attached" aria-label="Attached files">
          <For each={attached}>{(f) => (
            <li title={f.name} style={{ "--part": `${Math.round((f.part ?? 0) * 100)}%` }}>
              <FileName name={f.name} about={f.part === undefined ? f.about : `Copying ${Math.round(f.part * 100)}%`} />
              <Tool icon="close" label={`Remove ${f.name}`} title="Remove" onClick={() => unhold(f.key)} />
            </li>
          )}</For>
        </ul>
      </Show>
      <textarea
        ref={box} rows={1} aria-label="Message" readOnly={speaking()}
        placeholder={over() ? "Drop files or folders here" : listening() && voice.free ? "Just talk, or start typing" : busy() ? TOUCH ? "Add to the work" : "Enter: tell it now. Tab: send when it is done" : "What should Tephra do?"}
        onInput={(e) => { setShut(false); setText(e.currentTarget.value); back = 0; setNote(""); quiet(); fit(); look(); }}
        onPaste={(e) => { if (e.clipboardData?.files.length) { e.preventDefault(); given(e.clipboardData).then(add); } }}
        onBlur={() => { search++; setFiles(null); setShut(true); }}
        onFocus={() => setShut(false)}
        onKeyDown={keys}
      />
      <Show when={note() || voice.problem || computer.problem}><div class="note">{note() || voice.problem || computer.problem}</div></Show>
      <div class="go" classList={{ talks: listening() && voice.free }}>
        <WakeSign />
        <Show when={voice.stage === "offer"}>
          <Pick up label="Speech model" value={voice.pick} choices={VOICE_MODELS}
            onPick={(v) => (v === "custom" ? pickCustomVoice().catch(() => {}) : setVoicePick(v as VoiceKind))} />
          <Button onClick={() => getVoice(voice.pick)}>Get it</Button>
        </Show>
        <Show when={voice.stage === "download"}><span class="hint">Getting {VOICE_SHORT[voice.downloading || voice.pick] ?? "voice"}: {Math.round(voice.done / 1e6)} of {Math.round((voice.total || VOICE_SIZES[voice.downloading || voice.pick] || VOICE_SIZES.full) / 1e6)} MB{fmtRate(voice.rate) ? ` · ${fmtRate(voice.rate)}` : ""}</span></Show>
        <Show when={computer.stage === "offer"}><span class="hint">Using the PC needs a 79 MB download from NVIDIA, once.</span><Button onClick={getComputer}>Get it</Button></Show>
        <Show when={computer.stage === "download"}><span class="hint">Getting it: {Math.round(computer.done / 1048576)} of {Math.round((computer.total || 82_556_425) / 1048576)} MB{fmtRate(computer.rate) ? ` · ${fmtRate(computer.rate)}` : ""}</span></Show>
        <Show when={listening()}><span class="wave" aria-hidden="true"><Index each={voice.wave}>{(x) => <i style={{ transform: `scaleY(${0.08 + x() * 0.92})` }} />}</Index></span><span class="hint">{voice.free ? <><b>Listening</b><small>Pause to send</small></> : `Listening ${Math.floor(voice.seconds / 60)}:${String(voice.seconds % 60).padStart(2, "0")}`}</span></Show>
        <Show when={voice.stage === "writing"}><span class="hint">Writing it down</span></Show>
        <label class="attach" title={WEB ? "Attach files" : "Attach files. You can also drop or paste them"}><input type="file" multiple onChange={(e) => { add([...(e.currentTarget.files ?? [])].map(single)); e.currentTarget.value = ""; }} aria-label="Attach files" /><Icon name="paperclip" /></label>
        <Show when={HEARS}><span class="ear" style={{ "--level": `${voice.level}` }}>
          <Show when={listening()}><i /><i /><i /></Show>
          <IconButton size="large" variant="ghost-muted" class="mic" classList={{ on: listening() }} icon={MIC} disabled={!!voice.stage && !listening() && voice.stage !== "offer"}
            onClick={() => (listening() && voice.free ? finish() : talk(begin, post))} aria-label={dictating() ? "Stop and write it down" : listening() ? "Turn the mic off" : "Talk"} aria-pressed={listening()} title={listening() && voice.free ? "Turn the mic off (Ctrl+H)" : dictating() ? "Stop and write it down (Enter), or throw it away (Esc)" : "Talk (Ctrl+M or Ctrl+D)"} />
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
            <Button onClick={queue} title="Tab: send when it is done">Send later</Button>
            <IconButton size="large" variant="submit" class="send" icon={<Icon name="arrow-up" />} onClick={send} aria-label="Send now" title="Enter: tell it now" />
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
