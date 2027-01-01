// The list of a long job, without a window: node --test tests/plan.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { doneIn, goOnWords, isOpen, jobAfter, nextTry } from "../src/plan.ts";

const plan = (...states) => states.map((status, n) => ({ step: `Point ${n}`, status }));

test("a list is open until every point is done", () => {
  assert.equal(isOpen([]), false);
  assert.equal(isOpen(plan("completed", "completed")), false);
  assert.equal(isOpen(plan("completed", "inProgress")), true);
  assert.equal(doneIn(plan("completed", "inProgress", "pending", "completed")), 2);
});
test("a job keeps its name until it is done or another list takes its place", () => {
  assert.equal(jobAfter({ plan: [] }, plan("pending"), "t1"), "t1");
  assert.equal(jobAfter({ plan: plan("completed", "pending"), job: "t1" }, plan("completed", "completed"), "t2"), "t1");
  assert.equal(jobAfter({ plan: plan("completed", "completed"), job: "t1" }, plan("pending"), "t3"), "t3");
  assert.equal(jobAfter({ plan: plan("pending"), job: "t1" }, [{ step: "Something else", status: "pending" }], "t3"), "t3");
});
test("the words to go on hold every point with how it stands", () => {
  assert.ok(goOnWords(plan("completed", "inProgress", "pending")).endsWith("\n\n✓ Point 0\n● Point 1\n○ Point 2"));
});
test("without a further point done a job goes on by itself twice at most", () => {
  let last;
  for (let n = 0; n < 2; n++) assert.ok((last = nextTry(last, "a", 3)));
  assert.equal(nextTry(last, "a", 3), null);
  assert.equal(nextTry(last, "a", 4).times, 1);
  assert.equal(nextTry(last, "b", 3).times, 1);
});
