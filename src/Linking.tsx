// What a browser shows until it is linked, and when the PC is out of reach.
import { type JSX, Match, onMount, Show, Switch } from "solid-js";
import { Left } from "./Left";
import { follow, link } from "./sync";

export function Linking(p: { children: JSX.Element }) {
  onMount(follow);
  return (
    <Switch>
      <Match when={link().is === "number"}>
        <div class="linking"><strong>{link().number}</strong><Left until={link().until!} /><p>Type this number in Tephra on the PC to link this device.</p></div>
      </Match>
      <Match when={link().is === "wait"}><div class="linking"><p>Connecting…</p></div></Match>
      <Match when={true}>
        {p.children}
        <Show when={link().is === "lost"}><div class="lost" role="status">Tephra on the PC cannot be reached. Trying again…</div></Show>
      </Match>
    </Switch>
  );
}
