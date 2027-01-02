// The list of a long job under the last message, and what can be done with it once the work has stopped.
import { For, Show } from "solid-js";
import { Button } from "@opencode/ui/button";
import { doWish, dropJob, dropWish, notNow, takeUp } from "./jobs";
import { doneIn, isOpen } from "./plan";
import { current, state } from "./store";
import { isReminder } from "./wish";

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

/** What the user wanted later, once nothing is under way or waiting to be. Nothing here happens by itself. */
export function Wishes(p: { live: boolean }) {
  return (
    <Show when={!p.live && !current()?.goesOn && !current()?.queue.length}>
      <For each={current()?.wishes}>{(w) => (
        <div class="went-back wish" role="status">
          <span>You wanted this later: <q>{w}</q></span>
          <span class="sure">
            <Show when={!isReminder(w)} fallback={<Button size="small" title="Takes this reminder away" onClick={() => dropWish(w)}>Got it</Button>}>
              <Button size="small" variant="contrast" disabled={state.phase !== "ready"} title="Sends this to the model now" onClick={() => doWish(w)}>Do it now</Button>
              <Button size="small" title="Takes this away. Nothing is done" onClick={() => dropWish(w)}>Forget it</Button>
            </Show>
          </span>
        </div>
      )}</For>
    </Show>
  );
}
