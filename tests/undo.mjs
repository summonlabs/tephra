// What belongs together when work is undone, and what is said about it, without a window: node --test tests/undo.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { jobTurns, requests, told, turnsOf } from "../src/undo.ts";

const kept = (turn, began, more = {}) => ({ turn, session: "s", began, over: true, undone: false, undoes: [], files: [{ path: "C:\\a.txt", kind: "changed", kept: true }], gone: [], unknown: [], open: [], ...more });
const turns = [{ id: "t1", began: 10 }, { id: "t2", began: 20 }, { id: "t3", began: 30 }];
const report = (more) => ({ id: null, back: [], removed: [], asks: [], held: [], lost: [], failed: [], stay: [], gone: [], unknown: [], open: [], commands: [], ...more });

test("a chat's requests come newest first, and helpers belong to the one they began in", () => {
  const all = [kept("t1", 11), kept("helper", 15), kept("t3", 31), kept("other", 12, { session: "x" }), kept("t2", 21, { undone: true }), kept("undo-1", 40, { undoes: ["t2"] })];
  assert.deepEqual(requests(all, "s", turns).map((g) => g.map((k) => k.turn)), [["t3"], ["t1", "helper"]]);
});
test("a request that only sent something counts, one that did nothing does not", () => {
  assert.equal(requests([kept("t1", 11, { files: [], gone: ["Send in Inbox"] })], "s", turns).length, 1);
  assert.equal(requests([kept("t1", 11, { files: [] })], "s", turns).length, 0);
});
test("a job is all of its turns, and no other", () => {
  const all = [kept("t1", 11), kept("t2", 21), kept("helper", 25), kept("t3", 31)];
  assert.deepEqual(jobTurns(all, "s", turns, "t2").sort(), ["helper", "t2", "t3"]);
  assert.deepEqual(jobTurns(all, "s", turns, "t1", "t2").sort(), ["helper", "t1", "t2"]);
  assert.deepEqual(jobTurns(all, "s", turns, "gone"), []);
  // Its first turn is not loaded in the chat, but there are copies of it.
  assert.deepEqual(jobTurns(all, "s", turns.slice(1), "t1", "t2").sort(), ["helper", "t1", "t2"]);
  // A request after the job is no part of it, also when the last one of the job changed nothing.
  assert.deepEqual(jobTurns([kept("t1", 11), kept("t3", 31)], "s", turns, "t1", "t2"), ["t1"]);
});
test("the turns of a chat are found in its items", () => {
  assert.deepEqual(turnsOf([{ turnId: "t1", startedAtMs: 5 }, { turnId: "t1", startedAtMs: 9 }, {}, { turnId: "t2", at: 12 }]), [{ id: "t1", began: 5 }, { id: "t2", began: 12 }]);
});
test("what was not undone is always said", () => {
  assert.equal(told(report({ id: "u", back: ["C:\\x\\a.docx", "C:\\b.txt"], removed: ["C:\\c.txt"] })).line, "Put back a.docx and b.txt, moved c.txt to the recycle bin");
  const mail = told(report({ gone: ["Send in Inbox"] }));
  assert.equal(mail.line, "No file was put back. Send in Inbox cannot be undone");
  assert.ok(!mail.ask);
  const both = told(report({ back: ["C:\\a.txt"], asks: [["C:\\b.txt", "others"]], held: [["C:\\n.txt", "Notepad", false]] }));
  assert.ok(both.ask && both.full.includes("b.txt was changed by someone else as well") && both.full.includes("n.txt is open in Notepad") && both.full.includes("Ask the user"));
  assert.ok(both.line.endsWith("and 1 more"));
});
test("a question names the files, or how many there are", () => {
  const some = told(report({ asks: [["C:\\a.txt", "meanwhile"], ["C:\\b.txt", "meanwhile"]] }));
  assert.ok(some.line.includes("A.txt and b.txt changed while a command was running") || some.line.includes("a.txt and b.txt changed while a command was running"), some.line);
  const many = told(report({ asks: Array.from({ length: 50 }, (_, n) => [`C:\\${n}.txt`, "meanwhile"]) }));
  assert.ok(many.line.includes("50 files, such as 0.txt, 1.txt, 2.txt") && !many.line.includes("more"), many.line);
  assert.ok(many.full.includes("and 10 more, which the user sees under the request"));
});
test("what stays where it is is said", () => {
  const r = told(report({ stay: [["C:\\x.pdf", "older"], ["C:\\y.zip", "unsure"]] }));
  assert.ok(r.full.includes("x.pdf stays where it is") && r.full.includes("y.zip stays where it is") && !r.ask);
});
