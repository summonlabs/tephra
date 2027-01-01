// The list of a long job: the plan of the model, which Tephra keeps until every point is done. No imports, so tests/plan.mjs can run it.
export type Point = { step: string; status: string };
/** Whether something is left to do. */
export const isOpen = (plan: Point[]) => plan.some((p) => p.status !== "completed");
export const doneIn = (plan: Point[]) => plan.filter((p) => p.status === "completed").length;

/** The name of the job a list belongs to: the turn that began it. A list that shares a point with the unfinished one before it goes on with that job. */
export function jobAfter(old: { plan: Point[]; job?: string }, plan: Point[], turn: string): string {
  const goesOn = !!old.job && isOpen(old.plan) && plan.some((p) => old.plan.some((o) => o.step === p.step));
  return goesOn ? old.job! : turn;
}

const MARKS: Record<string, string> = { completed: "✓", inProgress: "●" };
/** What the model gets when the user has a job taken up again. */
export const goOnWords = (plan: Point[]) => `Go on with this job. What is completed (✓) stays as it is and is not done again. The point under way (●) may be half done or done already, and so may the one after it: \
look how things stand there first, then do only what is missing.\n\n${plan.map((p) => `${MARKS[p.status] ?? "○"} ${p.step}`).join("\n")}`;

/** So often a job goes on by itself without a further point done. Then something in the job itself breaks it off. */
const TRIES = 2;
export type Tried = { job: string; done: number; times: number };
/** The next try, or null if there were enough. */
export function nextTry(last: Tried | undefined, job: string, done: number): Tried | null {
  const same = last?.job === job && last.done === done;
  return same && last.times >= TRIES ? null : { job, done, times: same ? last.times + 1 : 1 };
}
