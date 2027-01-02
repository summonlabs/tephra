// Takes up a job again that broke off. The list itself comes from the model and is kept by store.ts and jobs.rs.
// After a restart of Tephra a job waits for the user's press. Only where Basalt or Codex broke off while Tephra ran, and only if
// the user has chosen so, it goes on by itself: in the open chat, told half a minute ahead.
import { isAlone } from "./alone";
import { far, invoke } from "./bridge";
import { notify } from "./notify";
import { doneIn, goOnWords, isOpen, nextTry, type Tried } from "./plan";
import { settings } from "./settings";
import { current, idle, loadedModel, sentence, set, setWishes, state, submit } from "./store";

const WAIT = 30_000;

/** Goes on with the list of the open chat. */
export const takeUp = far("takeUp", async () => {
  const s = current();
  if (!s || s.turn || s.checking || !isOpen(s.plan)) return;
  notNow();
  await submit(goOnWords(s.plan)).catch((e) => set("sessions", s.id, "error", sentence(e)));
});
/** Leaves a job that would go on by itself to the user. */
export const notNow = far("notNow", () => { if (state.active) set("sessions", state.active, { broke: false, goesOn: false }); });
/** Forgets the list. What was done stays. */
export const dropJob = far("dropJob", () => {
  const s = current();
  if (!s || s.turn) return;
  set("sessions", s.id, { plan: [], job: "", broke: false, goesOn: false });
  return invoke("job_keep", { id: s.id, job: "", plan: [] });
});

/** Sends a wish for later as it is. It stays in the list until the turn about it has come to its end. */
export const doWish = far("doWish", async (wish: string) => {
  const s = current();
  if (!s || s.turn || s.checking || !s.wishes?.includes(wish)) return;
  notNow();
  await submit(wish).catch((e) => set("sessions", s.id, "error", sentence(e)));
});
export const dropWish = far("dropWish", (wish: string) => { const s = current(); if (s?.wishes) setWishes(s.id, s.wishes.filter((w) => w !== wish)); });

const tried = new Map<string, Tried>();
let looking = false, due = 0;
/** Runs every few seconds in the window. */
export async function watchJobs() {
  const s = current();
  // Who opens another chat meanwhile gets the half minute anew when they come back.
  for (const o of Object.values(state.sessions)) if (o.goesOn && o.id !== s?.id) { tried.delete(o.id); set("sessions", o.id, "goesOn", false); }
  // A scheduled run never goes on by itself: its next message would count as the user's own, with all their rights.
  if (looking || !s?.broke || isAlone(s.id) || s.turn || s.checking || !settings.carryOn || !isOpen(s.plan) || state.phase !== "ready" || !idle()) return;
  if (s.goesOn) { if (Date.now() >= due) await takeUp(); return; }
  looking = true;
  try {
    if (!loadedModel(await invoke<any>("basalt_models").catch(() => ({})))) return;
    // The user may have done something meanwhile.
    if (state.active !== s.id || !s.broke || s.turn) return;
    const next = nextTry(tried.get(s.id), s.job ?? "", doneIn(s.plan));
    if (!next) return notNow();
    tried.set(s.id, next);
    due = Date.now() + WAIT;
    set("sessions", s.id, "goesOn", true);
    notify(s.id, `Continues in half a minute: ${s.title}`, `${doneIn(s.plan)} of ${s.plan.length} points are done. Open Tephra to stop it.`);
  } finally { looking = false; }
}
