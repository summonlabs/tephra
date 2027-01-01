// The list of a long job under the last message, and what can be done with it once the work has stopped.
import { For, Show } from "solid-js";
import { Button } from "@opencode/ui/button";
import { dropJob, notNow, takeUp } from "./jobs";
import { doneIn, isOpen } from "./plan";
import { current, state } from "./store";

export function Job(p: { live: boolean }) {
  const plan = () => current()?.plan ?? [];
  return (
    <Show when={plan().length}>
      <ul class="plan"><For each={plan()}>{(s) => <li class={s.status}>{s.step}</li>}</For></ul>
      <Show when={!p.live && isOpen(plan())}>
        <div class="went-back" role="status">
          <span>{doneIn(plan())} of {plan().length} done.{current()!.goesOn ? " Continues by itself in half a minute." : ""}</span>
          <span class="sure">
            <Button size="small" variant="contrast" disabled={state.phase !== "ready"} title="Looks how things stand first. What is done is not done again" onClick={takeUp}>Continue</Button>
            <Show when={current()!.goesOn} fallback={<Button size="small" title="The job is not continued. What was done stays" onClick={dropJob}>Forget the list</Button>}>
              <Button size="small" onClick={notNow}>Not now</Button>
            </Show>
          </span>
        </div>
      </Show>
    </Show>
  );
}
