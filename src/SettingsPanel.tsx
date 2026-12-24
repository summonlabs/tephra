import { Button } from "@opencode/ui/button";
import { Switch } from "@opencode/ui/switch";
import { TextInput } from "@opencode/ui/text-input";
import { invoke, WEB } from "./bridge";
import { createEffect, createMemo, createResource, createSignal, For, Show, type JSX } from "solid-js";
import { Pick, SidePanel } from "./parts";
import { PanelTabs } from "./PanelTabs";
import { BAR, change, clampTokens, compactLimit, most, settings, VIEWS } from "./settings";
import { compactNow, current, currentModel, idle, restartSoon, sentence, state, useAddress } from "./store";
import { restore } from "./restore";
import { forget, remote, switchPhone, switchRemote } from "./remote";
import { goBack, runUpdate, update } from "./update";
import { Copy } from "./chat";

const Row = (p: { name: string; hint?: string; children: JSX.Element }) => (
  <div class="setting"><div><div>{p.name}</div><Show when={p.hint}><small>{p.hint}</small></Show></div><div class="control">{p.children}</div></div>
);
const Toggle = (p: { name: string; hint?: string; on: boolean; set: (on: boolean) => void }) => (
  <Row name={p.name} hint={p.hint}><Switch checked={p.on} onChange={p.set} hideLabel>{p.name}</Switch></Row>
);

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
    <section>
      <h3>Compaction</h3>
      <Show when={context()} fallback={<p class="note">Load a model in Basalt to set this.</p>}>
        <p class="note">When a session reaches this size, Codex sums it up to make room.</p>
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
    </section>
  );
}

/** Basalt reads its context length only when it starts, so a new one waits in its config until then. */
function ContextLength() {
  const id = () => currentModel()?.id;
  const [saved, { mutate }] = createResource(id, (id) => invoke<number | null>("basalt_context", { id }));
  const [wrong, setWrong] = createSignal("");
  const now = () => currentModel()!.context_length ?? 0;
  const value = () => (saved.error ? now() : saved() ?? now());
  const set = async (tokens: number) => {
    setWrong("");
    // Lengths Basalt could not use are not taken; the box goes back to the one it had.
    if (tokens < 8192 || tokens > 1_048_576) return;
    try {
      await invoke("set_basalt_context", { id: id(), tokens: Math.round(tokens) });
      mutate(Math.round(tokens));
    } catch (e) {
      setWrong(sentence(e));
    }
  };
  return (
    <Show when={id()}>
      <Row name="Context length" hint={saved.error ? sentence(saved.error) : value() !== now() ? `Current: ${now().toLocaleString("en-US")}; changes to ${value().toLocaleString("en-US")} on Basalt restart.` : "Used each time Basalt starts."}>
        <Show when={!saved.error} fallback={<span>{now().toLocaleString("en-US")} tokens</span>}><NumberBox label="Context length" value={value()} unit="tokens" set={set} typing={() => setWrong("")} /></Show>
      </Row>
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
    </Show>
  );
}

/** Apps that run as administrator take clicks and keys only from a Tephra that does too. */
function Admin() {
  const [on] = createResource(() => invoke<boolean>("admin"));
  const [wrong, setWrong] = createSignal("");
  const set = (on: boolean) => {
    if (!idle()) return void setWrong("Tephra has to start again for this. Wait until the current work is finished, or stop it.");
    setWrong("");
    invoke("set_admin", { on }).catch((e) => setWrong(sentence(e)));
  };
  return (
    <>
      <Toggle name="Run as administrator" hint="Lets the model use apps that run as administrator. Its commands get those rights too. Tephra will restart after turning this on." on={!!on()} set={set} />
      <Show when={wrong()}><p class="error">{wrong()}</p></Show>
    </>
  );
}

function Remote() {
  return (
    <section>
      <h3>In the browser and on your phone</h3>
      <div class="card">
        <Toggle name="Local address" hint="Use Tephra from a web page or a script on this PC." on={settings.remote} set={switchRemote} />
        <Show when={remote.error}><p class="error">{remote.error}</p></Show>
        <Show when={remote.link}><div class="link"><code>{remote.link}</code><Copy text={() => remote.link} label="Copy the address" /></div></Show>
        <Show when={settings.remote}>
          <Toggle name="Phone too" hint="For devices on your home network that you link, one by one." on={settings.phone} set={switchPhone} />
          <Show when={remote.phone}>
            <div class="link"><code>{remote.phone}</code><Copy text={() => remote.phone} label="Copy the phone's address" /></div>
            <p class="note">{remote.asking ? "Making Windows let phones in. Say yes if it asks." : "Open it on the phone, on the same Wi-Fi. It shows a number to type here."}</p>
          </Show>
          <For each={settings.devices}>{(d) => <Row name={d.name} hint={`Linked ${new Date(d.since).toLocaleDateString()}`}><Button onClick={() => forget(d.id)}>Remove</Button></Row>}</For>
        </Show>
      </div>
    </section>
  );
}

function Restore() {
  const [sure, setSure] = createSignal(false), [wrong, setWrong] = createSignal("");
  const go = () => { setSure(false); setWrong(""); restore().catch((e) => setWrong(sentence(e))); };
  return (
    <section>
      <h3>Start over</h3>
      <div class="card">
        <Row name="Original settings" hint={WEB ? "Puts the look of Tephra on this device back to how it was at first. The PC's settings stay as they are."
          : "Puts everything here back to how it was when you first opened Tephra. Your chats stay. Linked devices are removed, and Tephra restarts if it runs as administrator."}>
          <Show when={sure()} fallback={<Button onClick={() => setSure(true)}>Restore</Button>}>
            <Button variant="danger" onClick={go}>Restore</Button><Button onClick={() => setSure(false)}>Cancel</Button>
          </Show>
        </Row>
        <Show when={wrong()}><p class="error">{wrong()}</p></Show>
      </div>
    </section>
  );
}

export function SettingsPanel() {
  const [wrong, setWrong] = createSignal("");
  const address = async (url: string) => {
    try { await useAddress(url); setWrong(""); } catch (e) { setWrong(sentence(e)); }
  };
  return (
    <SidePanel label="Settings" head={<PanelTabs />}>
      <div class="files settings">
        <section>
          <h3>Chat</h3>
          <div class="card">
          <Row name="View" hint={VIEWS.find((v) => v.value === settings.view)?.hint}><Pick label="Chat view" value={settings.view} choices={VIEWS} onPick={(v) => change("view", v)} /></Row>
          <Toggle name="Open the last chat" hint="At launch, instead of the start screen." on={settings.reopen} set={(v) => change("reopen", v)} />
          <Toggle name="Checker" hint="A second session checks finished work." on={settings.checker} set={(v) => change("checker", v)} />
          </div>
        </section>
        <Compaction />
        <Show when={!WEB}><section>
          <h3>Use this PC</h3>
          <div class="card"><Admin /></div>
        </section></Show>
        <Show when={!WEB}><section>
          <h3>Window</h3>
          <div class="card"><Toggle name="Close to tray" hint="Closing the window leaves Tephra running beside the clock, so work goes on and your phone stays connected. Right-click its icon there to quit." on={settings.tray} set={(v) => change("tray", v)} /></div>
        </section></Show>
        <Show when={!WEB}><Remote /></Show>
        <section>
          <h3>Bottom bar</h3>
          <div class="card">
          <For each={BAR}>{(b) => <Toggle name={b.label} on={settings.bar[b.value]} set={(v) => change("bar", b.value, v)} />}</For>
          </div>
        </section>
        <section>
          <h3>Look</h3>
          <div class="card">
          <Row name="Start screen brightness"><input type="range" aria-label="Background brightness" min="0" max="100" value={settings.brightness} onInput={(e) => change("brightness", +e.currentTarget.value)} /><NumberBox label="Background brightness percent" value={settings.brightness} unit="%" set={(n) => change("brightness", Math.round(Math.min(100, n)))} /></Row>
          <Row name="Text size"><NumberBox label="Text size" value={settings.zoom} unit="%" set={(n) => change("zoom", Math.round(Math.min(200, Math.max(70, n))))} /></Row>
          </div>
        </section>
        <section>
          <h3>Basalt</h3>
          <div class="card">
          <Row name="Address"><TextInput class="address" aria-label="Basalt address" placeholder="http://127.0.0.1:8080" value={settings.address} onChange={(e) => address(e.currentTarget.value)} /></Row>
          <Show when={wrong()}><p class="error">{wrong()}</p></Show>
          <ContextLength />
          </div>
        </section>
        <section>
          <h3>Codex</h3>
          <div class="card">
          <Row name={update.version ? `Version ${update.version}` : "Not installed"} hint={update.step === "offer" ? `${update.latest} is out.` : undefined}>
            <Show when={update.step === "offer"}><Button variant="contrast" onClick={runUpdate}>{update.version ? "Update" : "Get it"}</Button></Show>
            <Show when={update.canGoBack}><Button onClick={goBack}>Go back</Button></Show>
          </Row>
          </div>
        </section>
        <Restore />
      </div>
    </SidePanel>
  );
}
