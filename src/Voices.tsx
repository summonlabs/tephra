// The voices of Talk back in one list: Tephra's own, the voice files that the user adds, and those of Windows. Each can be heard before it is
// chosen. One that is not on this PC yet is fetched by that, so there is no step for it. Only the model they all need is a button.
import { createEffect, createSignal, For, Show } from "solid-js";
import { Channel } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { Button } from "@opencode/ui/button";
import { Icon } from "@opencode/ui/icon";
import { invoke } from "./bridge";
import { change, settings } from "./settings";
import { Row, Slide } from "./SettingsPanel";
import { endSample, OWN, ownVoice, refreshTalkers, say, setTalkers, setVolume, talkers, voiceNames } from "./speak";

const MB = 66, EACH = 0.256, FIRST = 5;
/** Stands for nothing picked. */
const ANY = "windows";
const SAMPLE = "Hello. This is how I sound when I read an answer to you.";
const [done, setDone] = createSignal(-1);

/** Fetches what is missing of the model and the voices that come with it, one file after the other. */
async function get() {
  let before = 0, last = 0;
  const progress = new Channel<[number, number]>();
  progress.onmessage = ([n]) => { if (n < last) before += last; last = n; setDone(Math.round((before + n) / 1e6)); };
  setDone(0);
  try { setTalkers(await invoke("talk_get", { progress })); } finally { setDone(-1); }
}

/** A line of the list. `voice` is how it stands in the settings, and is missing while the voice is not on this PC. */
type Line = { id: string; name: string; who: string; voice?: string };
const PARTS = ["Recommended", "Added by you", "More voices", "Windows"] as const;
/** Who opens the list sees a handful. These stand behind one line, unless there is nothing before it. */
const FOLDED: readonly string[] = ["More voices", "Windows"];
function lines(part: (typeof PARTS)[number]): Line[] {
  const { ready, voices, list } = talkers();
  if (part === "Windows") return [...(ready ? [] : [{ id: ANY, name: "Windows' own choice", who: "", voice: "" }]), ...voiceNames().map((v) => ({ id: v, name: v.replace(/^Microsoft /, "").replace(/ - .*/, ""), who: v.match(/ - (.*)/)?.[1] ?? "", voice: v }))];
  if (!ready) return [];
  if (part === "Added by you") return voices.filter((v) => v.own).map((v) => ({ id: OWN + v.name, name: v.name, who: "", voice: OWN + v.name }));
  return (list ?? []).filter((l) => l.first === (part === "Recommended")).map((l) => ({ id: `list:${l.name}`, name: l.name, who: l.who, voice: l.voice ? OWN + l.voice : undefined }));
}
const all = () => PARTS.flatMap(lines);
/** The one that is used now. */
const now = () => { const own = ownVoice(), v = settings.speak.voice, want = own ? OWN + own : v.startsWith(OWN) ? "" : v; return all().find((l) => l.voice === want); };

/** What the last press is doing, and what went wrong with it. Kept here, so that it goes on while the list is closed. */
const [busy, setBusy] = createSignal<{ id: string; is: "fetch" | "play" } | null>(null), [failed, setFailed] = createSignal<{ id: string; why: string } | null>(null);
let press = 0, choice = 0;
const choose = (voice: string) => change("speak", "voice", voice);
const why = (e: unknown) => (/connect|lookup|resolve|host|network|timed? ?out|too long/i.test(String(e)) ? "No connection" : /damaged/.test(String(e)) ? "The download was damaged" : `It was not fetched: ${String(e).replace(/\.$/, "")}`) + ". Press it again.";
const late = () => new Promise<never>((_, no) => setTimeout(() => no("too long"), 30_000));

/** Lets this voice speak, and takes it for the answers too if it was chosen. The last press counts. Only a choice takes back a choice. */
async function use(id: string, chosen: boolean) {
  const mine = ++press, pick = chosen ? ++choice : 0, line = all().find((l) => l.id === id);
  if (!line) return;
  endSample();
  setFailed(null);
  let voice = line.voice;
  if (voice === undefined) {
    setBusy({ id, is: "fetch" });
    try {
      const [name, info] = await Promise.race([invoke<[string, ReturnType<typeof talkers>]>("talk_fetch", { name: line.name }), late()]);
      setTalkers(info);
      voice = OWN + name;
    } catch (e) {
      // A choice that failed is told of even if another voice is being heard by now.
      if (mine === press) setBusy(null);
      if (mine === press || (pick && pick === choice)) setFailed({ id, why: why(e) });
      return;
    }
  }
  if (pick && pick === choice) choose(voice);
  if (mine !== press) return;
  setBusy({ id, is: "play" });
  say(SAMPLE, voice, (wrong) => { if (mine !== press) return; setBusy(null); if (wrong) setFailed({ id, why: `It did not speak: ${wrong}` }); });
}
const stop = () => { press++; setBusy(null); endSample(); };

function List(p: { close: () => void }) {
  const [at, setAt] = createSignal(now()?.id ?? all()[0]?.id);
  const many = () => PARTS.filter((x) => FOLDED.includes(x)).flatMap(lines), folds = () => many().length < all().length;
  // The voice that is used is always seen.
  const [more, setMore] = createSignal(many().some((l) => l.id === at()));
  /** What comes out stands below the edge of the list otherwise, and the press would seem to do nothing. */
  const unfold = (e: MouseEvent & { currentTarget: HTMLElement }) => { const line = e.currentTarget; if (setMore(!more())) line.parentElement!.scrollTo({ top: line.offsetTop - 8, behavior: "smooth" }); };
  const parts = () => PARTS.filter((x) => lines(x).length && (!FOLDED.includes(x) || !folds() || more()));
  /** Up and down go from line to line, left and right between a voice and its button, and Tab leaves the list. */
  const keys = (e: KeyboardEvent & { currentTarget: HTMLElement }) => {
    const from = e.target as HTMLElement, rows = [...e.currentTarget.querySelectorAll<HTMLElement>("li, .more")], row = rows.indexOf(from.closest<HTMLElement>("li, .more")!), side = from.matches(".who") ? ".who" : ".hear";
    const to = { ArrowDown: Math.min(row + 1, rows.length - 1), ArrowUp: Math.max(row - 1, 0), Home: 0, End: rows.length - 1, ArrowLeft: row, ArrowRight: row }[e.key];
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); return p.close(); }
    if (row < 0 || to === undefined) return;
    e.preventDefault();
    if (rows[to].matches(".more")) return rows[to].focus();
    rows[to].querySelector<HTMLElement>(e.key === "ArrowLeft" ? ".who" : e.key === "ArrowRight" ? ".hear" : side)?.focus();
  };
  const show = (box: HTMLElement) => queueMicrotask(() => { const on = box.querySelector<HTMLElement>("[aria-checked=true]"); if (on) box.scrollTop = on.offsetTop - box.clientHeight / 2; });
  return (
    <div class="voices" id="voices" ref={show} role="radiogroup" aria-label="Voices" onKeyDown={keys}>
      <For each={[...parts().filter((x) => !FOLDED.includes(x)), ...(folds() ? ["fold" as const] : []), ...parts().filter((x) => FOLDED.includes(x))]}>{(part) => part === "fold" ? (
        <button class="more" aria-expanded={more()} onClick={unfold}><span>More voices</span><small>{many().length}</small><Icon name="chevron-down" /></button>
      ) : (
        <section>
          <Show when={part !== "More voices" || !folds()}><h4>{part}</h4></Show>
          <ul>
            <For each={lines(part).map((l) => l.id)}>{(id) => {
              const line = () => lines(part).find((l) => l.id === id), is = () => (busy()?.id === id ? busy()!.is : ""), name = () => line()?.name ?? "";
              const wrong = () => (failed()?.id === id ? failed()!.why : ""), tab = () => (at() === id ? 0 : -1);
              return (
                <li onFocusIn={() => setAt(id)}>
                  <button class="who" role="radio" aria-checked={now()?.id === id} tabIndex={tab()} onClick={() => use(id, true)}>
                    <span><b>{name()}</b><small ref={(e) => createEffect(() => { if (wrong()) e.scrollIntoView({ block: "nearest" }); })} classList={{ minus: !!wrong() }} role={wrong() ? "alert" : undefined}>{wrong() || line()?.who}</small></span>
                  </button>
                  <Button class="hear" size="small" tabIndex={tab()} aria-label={`${is() === "play" ? "Stop" : is() ? "Fetching" : "Listen to"} ${name()}`} onClick={() => (is() === "play" ? stop() : use(id, false))}>{is() === "play" ? "Stop" : is() ? "Fetching" : "Listen"}</Button>
                </li>
              );
            }}</For>
          </ul>
        </section>
      )}</For>
    </div>
  );
}

export function Voices() {
  const [wrong, setWrong] = createSignal(""), [shown, setShown] = createSignal(false);
  let head!: HTMLButtonElement;
  const mine = () => talkers().voices.find((v) => v.own && OWN + v.name === now()?.voice);
  const attempt = (f: () => Promise<unknown>) => () => { setWrong(""); f().catch((e) => setWrong(String(e))); };
  const add = async () => {
    const path = await open({ title: "Pick a voice file", multiple: false, filters: [{ name: "Voice", extensions: ["safetensors"] }] });
    if (typeof path !== "string") return;
    const name = await invoke<string>("talk_add", { path });
    await refreshTalkers();
    await use(OWN + name, true);
  };
  const gone = async (f: Promise<ReturnType<typeof talkers>>) => { stop(); choice++; setFailed(null); setTalkers(await f); choose(""); };
  const drop = async () => { const v = mine(); if (v) await gone(invoke("talk_drop", { name: v.name })); };
  const size = () => Math.round(MB + Math.max(0, talkers().voices.filter((v) => !v.own).length - FIRST) * EACH);
  return (
    <>
      <Show when={!talkers().ready}>
        <Row name="Natural voices" hint={`${talkers().list?.length || "Many"} voices that speak English and run on this PC. ${MB} MB, once.`}>
          <Show when={done() < 0} fallback={<span class="dim">{done()} of {MB} MB</span>}><Button onClick={attempt(get)}>Get them</Button></Show>
        </Row>
      </Show>
      <Show when={all().length > 1}>
        <Row name="Voice" hint="Press a voice to use it, or Listen to hear it first.">
          <button ref={head} class="voice-now" aria-label={`Voice: ${now()?.name ?? "none"}`} aria-expanded={shown()} aria-controls="voices" onClick={() => setShown(!shown())}><span>{[now()?.name, now()?.who].filter(Boolean).join(", ") || "Choose"}</span><Icon name="chevron-down" /></button>
        </Row>
        <Show when={shown()}><List close={() => { setShown(false); head.focus(); }} /></Show>
      </Show>
      <Slide name="Volume of the voice" hint="Only the voice. 100% is usual. The rest of the PC stays as loud as it is." value={settings.speak.volume} unit="%" min={10} max={200} step={10} set={(n) => { change("speak", "volume", n); setVolume(n); }} />
      <Show when={talkers().ready}>
        <Row name="A voice of your own" hint="Takes a voice file made for Phonon, which ends in .safetensors. A recording does not work."><Button onClick={attempt(add)}>Add a file</Button></Row>
        <Show when={mine()}>{(v) => <Row name={`Remove ${v().name}`} hint="Deletes Tephra's copy. Your file stays."><Button onClick={attempt(drop)}>Remove</Button></Row>}</Show>
        <Row name="Natural voices" hint={`Saved on disk, ${size()} MB.`}><Button onClick={attempt(() => gone(invoke("talk_remove")))}>Remove</Button></Row>
      </Show>
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
    </>
  );
}
