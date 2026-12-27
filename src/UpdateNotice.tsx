// The line at the foot of the sidebar about the Codex engine. It shows only when there is something to say.
import { Match, Show, Switch } from "solid-js";
import { Button } from "@opencode/ui/button";
import { Tool } from "./parts";
import { fmtRate } from "./rate";
import { dismiss, goBack, runUpdate, update } from "./update";

const mb = (n: number) => Math.round(n / 1e6);

export function UpdateNotice() {
  return (
    <Show when={update.step}>
      <section class="update" aria-live="polite">
        <Switch>
          <Match when={update.step === "offer"}>
            <span>{update.version ? `Codex ${update.latest} is out.` : "Tephra needs Codex."}</span>
            <Button size="small" variant="contrast" onClick={runUpdate}>{update.version ? "Update" : "Get it"}</Button>
          </Match>
          <Match when={update.step === "download"}>
            <span>{update.done ? `Downloading ${mb(update.done)}${update.total ? ` of ${mb(update.total)}` : ""} MB${fmtRate(update.rate) ? ` · ${fmtRate(update.rate)}` : ""}.` : "Starting the download."}</span>
            <div class="track"><div style={{ width: `${update.total ? (100 * update.done) / update.total : 0}%` }} /></div>
          </Match>
          <Match when={update.step === "wait"}><span>Waiting for your work to finish.</span></Match>
          <Match when={update.step === "test"}><span>Testing Codex {update.latest}.</span></Match>
          <Match when={update.step === "done"}>
            <span>Codex {update.version} is in use.</span>
            <Show when={update.canGoBack}><Button size="small" onClick={goBack}>Go back</Button></Show>
            <Tool icon="close" label="Dismiss" onClick={dismiss} />
          </Match>
          <Match when={update.step === "failed"}>
            <span title={update.detail}>{update.message}</span>
            <Show when={update.retry}><Button size="small" onClick={runUpdate}>Try again</Button></Show>
            <Tool icon="close" label="Dismiss" onClick={dismiss} />
          </Match>
        </Switch>
      </section>
    </Show>
  );
}
