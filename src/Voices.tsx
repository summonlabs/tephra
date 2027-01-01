// The voices of Talk back: Tephra's own, which are fetched once, those of Windows, and voice files that the user adds.
import { createSignal, Show } from "solid-js";
import { Channel } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { Button } from "@opencode/ui/button";
import { invoke } from "./bridge";
import { Pick } from "./parts";
import { change, settings } from "./settings";
import { Row, Slide } from "./SettingsPanel";
import { hush, OWN, refreshTalkers, say, setTalkers, setVolume, talkers, voiceNames } from "./speak";

const WHO: Record<string, string> = { Imogen: "British woman", Easton: "American man", Zoey: "American woman", Toby: "British man", Edwin: "British man" };
const MB = 66;
/** Stands for nothing picked, as a list shows no empty value. */
const ANY = "windows";
const [done, setDone] = createSignal(-1);

/** Fetches what is missing of the model and its voices, one file after the other. */
async function get() {
  let before = 0, last = 0;
  const progress = new Channel<[number, number]>();
  progress.onmessage = ([n]) => { if (n < last) before += last; last = n; setDone(Math.round((before + n) / 1e6)); };
  setDone(0);
  try { setTalkers(await invoke("talk_get", { progress })); } finally { setDone(-1); }
}

export function Voices() {
  const [wrong, setWrong] = createSignal("");
  const now = () => (talkers().ready && !settings.speak.voice ? OWN + talkers().voices[0]?.name : settings.speak.voice || ANY);
  const mine = () => talkers().voices.find((v) => v.own && OWN + v.name === now());
  const pick = (v: string) => { change("speak", "voice", v === ANY ? "" : v); hush(); say("This is how I sound."); };
  const attempt = (f: () => Promise<unknown>) => () => { setWrong(""); f().catch((e) => setWrong(String(e))); };
  const add = async () => {
    const path = await open({ title: "Pick a voice file", multiple: false, filters: [{ name: "Voice", extensions: ["safetensors"] }] });
    if (typeof path !== "string") return;
    const name = await invoke<string>("talk_add", { path });
    await refreshTalkers();
    pick(OWN + name);
  };
  const drop = async () => { const v = mine(); if (v) { hush(); setTalkers(await invoke("talk_drop", { name: v.name })); change("speak", "voice", ""); } };
  const remove = async () => { hush(); setTalkers(await invoke("talk_remove")); change("speak", "voice", ""); };
  const choices = () => [
    ...(talkers().ready ? talkers().voices.map((v) => ({ value: OWN + v.name, label: v.own ? `${v.name}, added by you` : `${v.name}, ${WHO[v.name]}` })) : [{ value: ANY, label: "Windows' own choice" }]),
    ...voiceNames().map((value) => ({ value, label: `Windows: ${value.replace(/^Microsoft /, "").replace(/ - .*/, "")}` })),
  ];
  return (
    <>
      <Show when={!talkers().ready}>
        <Row name="Natural voices" hint={`Imogen, Easton, Zoey, Toby and Edwin. They speak English and run on this PC. ${MB} MB, once.`}>
          <Show when={done() < 0} fallback={<span class="dim">{done()} of {MB} MB</span>}><Button onClick={attempt(get)}>Get them</Button></Show>
        </Row>
      </Show>
      <Show when={talkers().new?.length}>
        <Row name={`New: ${talkers().new!.map((n) => `${n}, ${WHO[n]}`).join("; ")}`} hint="A small file, under 1 MB. It then stands with the others.">
          <Show when={done() < 0} fallback={<span class="dim">Getting it</span>}><Button onClick={attempt(get)}>Get it</Button></Show>
        </Row>
      </Show>
      <Show when={choices().length > 1}><Row name="Voice"><Pick label="Voice" value={now()} choices={choices()} onPick={pick} /></Row></Show>
      <Slide name="Volume of the voice" hint="Only the voice. 100% is usual. The rest of the PC stays as loud as it is." value={settings.speak.volume} unit="%" min={10} max={200} step={10} set={(n) => { change("speak", "volume", n); setVolume(n); }} />
      <Show when={talkers().ready}>
        <Row name="A voice of your own" hint="Takes a voice file made for Phonon, which ends in .safetensors. A recording does not work."><Button onClick={attempt(add)}>Add a file</Button></Row>
        <Show when={mine()}>{(v) => <Row name={`Remove ${v().name}`} hint="Deletes Tephra's copy. Your file stays."><Button onClick={attempt(drop)}>Remove</Button></Row>}</Show>
        <Row name="Natural voices" hint={`Saved on disk, ${MB} MB.`}><Button onClick={attempt(remove)}>Remove</Button></Row>
      </Show>
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
    </>
  );
}
