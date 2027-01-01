// The lines of the panel "What Tephra did", without a window: node --test tests/did.mjs
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { describe, plainCommand } from "../src/command.ts";
import { acts, duration, going, knows, lines, past, spans, summary, took, wentOf } from "../src/did.ts";

// The chat's own words for the screen, cut out of the file, as the rest of it needs a window.
const computer = fs.readFileSync(new URL("../src/computer.ts", import.meta.url), "utf8"), from = computer.indexOf("export function onScreen");
const onScreen = new Function(`${stripTypeScriptTypes(computer.slice(from, computer.indexOf("\n}", from) + 2).replace("export ", ""))}; return onScreen`)();
const words = (i) => (i.type === "commandExecution" ? describe(plainCommand(i.command)) : i.type === "webSearch" ? "Searching the web" : i.server === "computer" ? onScreen(i.tool, i.arguments) : i.server === "tephra" ? i.words : `Using ${i.tool}`);

let n = 0;
/** A call as the engine reports it, which then goes through the same as in store.ts. */
const call = (tool, args, said = "Your mouse is at 1, 1.", status = "completed") => {
  const item = { id: `i${n++}`, type: "mcpToolCall", server: "computer", tool, arguments: args, status, result: status === "inProgress" ? null : { content: [{ type: "text", text: said }] } };
  return { ...item, result: null, went: wentOf(item) };
};
const ran = (command, status = "completed") => ({ id: `i${n++}`, type: "commandExecution", command, status, commandActions: [{ type: "unknown" }] });
const edit = (path, type = "update", status = "completed") => ({ id: `i${n++}`, type: "fileChange", status, changes: [{ path, diff: "", kind: { type } }] });
const of = (items, files, live) => lines(items.flatMap((i) => acts(i, words)), files, live);
const titles = (...a) => of(...a).map((l) => (l.done ? l.title : `NOT ${l.title}`));

test("a sheet reads as a person would tell it", () => {
  const all = [call("see", {}), call("window", { window: "Excel" }), call("work_in", { window: "Book1 - Excel" }), call("type", { text: "Rent\t1200" }), call("type", { text: "Power\t84" }), call("wait", { seconds: 2 })];
  assert.deepEqual(of(all, [{ path: "C:\\Desk\\Monthly costs.xlsx", kind: "new" }]), [
    { title: "Opened Excel", note: "", done: true }, { title: "Typed in Excel", note: "Rent 1200, Power 84", done: true }, { title: "Saved Monthly costs.xlsx", note: "", done: true }]);
});
test("what was refused is not told as done, although the engine calls it completed", () => {
  for (const said of ["Nothing was done: this is a scheduled task, and nobody is there.", 'It was not clicked: at that point is "B1"', "The key was not pressed", 'button "Send" was not used: something lies over it', "NOT CARRIED OUT, because you are going in circles.", 'Only a part was typed: 3 of 9 characters'])
    assert.deepEqual(of([call("click", { what: "Send" }, said)]), [{ title: "Click Send", note: "Not done", done: false }], said);
  assert.deepEqual(titles([call("click", { what: "Send" }, "error", "failed")]), ["NOT Click Send"]);
});
test("the answer is found behind the picture, in JSON in one text as the engine gives it", () => {
  const whole = (text) => JSON.stringify({ content: [{ type: "image", data: "/9j/".repeat(5000), mimeType: "image/jpeg" }, { type: "text", text }] });
  assert.deepEqual(titles([call("click", { what: "Send" }, whole('Nothing was done: "Send" is under something.')), call("click", { what: "Save" }, whole("Your mouse is at 1, 1."))]), ["NOT Click Send", "Clicked Save"]);
  assert.deepEqual(of([call("click", { what: "Send" }, '{"content":[cut off')]), []);
});
test("of a batch that stopped, only what went before counts", () => {
  const steps = [{ do: "click", what: "Name" }, { do: "use", name: "Save" }, { do: "click", what: "Send" }];
  assert.deepEqual(titles([call("steps", { steps }, "Did 1 of 3 steps, then stopped at step 2: It was not clicked. Not done: use Save, click Send")]), ["Clicked Name", "NOT Use Save"]);
  assert.equal(of([call("steps", { steps }, 'All 3 steps done. The field holds "Nothing was lost"')])[0].note, "Clicked Name, used Save, clicked Send");
});
test("a step whose outcome is not known is not claimed", () => {
  const { went, ...old } = call("click", { what: "Send" });
  assert.deepEqual(of([old]), []);
  assert.equal(wentOf({ ...old, result: null }), undefined);
});
test("a failed step that worked later is done, and one that was tried again says so", () => {
  const no = () => call("click", { what: "Send" }, "It was not clicked");
  assert.deepEqual(titles([no(), call("click", { what: "Send" })]), ["Clicked Send"]);
  assert.equal(of([no(), no(), no()])[0].note, "Not done, tried 3 times");
});
test("commands: the last try counts, looking around is left out", () => {
  const npm = (s) => ran("npm test", s);
  assert.deepEqual(of([ran("Get-Content a.txt"), npm("failed"), npm("failed"), npm()]), [{ title: "Ran the tests", note: "3 times, 2 with an error", done: true }]);
  assert.deepEqual(of([npm(), npm("failed")]), [{ title: "Running the tests", note: "Ended with an error", done: false }]);
  assert.equal(of([npm("declined")])[0].note, "Not allowed, so not done");
});
test("files: made stays made, a refused change is not done, many become one line", () => {
  assert.deepEqual(titles([edit("a.md", "add"), edit("a.md"), edit("b.md", "update", "declined"), edit("c.md", "delete")], [{ path: "C:\\x\\a.md", kind: "new" }]), ["Made a.md", "NOT Edit b.md", "Deleted c.md"]);
  assert.deepEqual(of(["a", "b", "c", "d", "e"].map((f) => edit(f))), [{ title: "Changed 5 files", note: "a, b, c and 2 more", done: true }]);
});
test("200 steps are at most ten lines, and the newest stay", () => {
  const all = Array.from({ length: 200 }, (_, k) => call("click", { what: `Button ${k}`, window: `File ${k} - Program ${k % 40}` }));
  const out = of(all);
  assert.equal(out.length, 10);
  assert.equal(out[0].title, "31 earlier steps");
  assert.equal(out[0].more, 0);
  assert.match(out.at(-1).title, /Program 39/);
});
test("what is under way is not done yet, and if the work was stopped it never was", () => {
  const all = [call("window", { window: "Excel" }), call("type", { text: "a" }, "", "inProgress")];
  assert.deepEqual(titles(all, [], true), ["Opened Excel"]);
  assert.equal(of(all).at(-1).note, "Stopped before it was done");
});
test("only looking, thinking and talking is no work", () => {
  assert.deepEqual(of([call("see", {}), call("controls", {}), call("work_in", { window: "Excel" }), { id: "a", type: "agentMessage", text: "Hi" }, { id: "b", type: "reasoning", text: "x" }]), []);
});
test("every word the chat uses for a step has its past", () => {
  const begins = (file, part) => [...fs.readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8").matchAll(part)].map((m) => m[1]);
  const all = [...begins("computer.ts", /return [^;]*?["`]([A-Z][\w-]+) /g), ...begins("own.ts", /case "\w+": return [^;]*?["`]([A-Z][\w-]+) /g), ...begins("command.ts", /"([A-Z][a-z]+ing) /g), ...begins("lessons.ts", /case "\w+": return [^;]*?["`]([A-Z][\w-]+) /g), "Searching", "Using", "Right-click", "Double-click", "Click", "Delete", "Change", "Schedule", "Pin", "Unpin", "Archive", "Bring", "Sort"];
  assert.ok(all.length > 50);
  assert.deepEqual(all.filter((w) => !knows(w)), []);
  assert.equal(past("Wait, and press OK whenever it shows up"), "Waited to press OK");
  assert.equal(going("Open Excel"), "Opening Excel");
});
test("the time and the line under the heading", () => {
  const s = spans([{ id: "1", type: "x", turnId: "a", startedAtMs: 1000, completedAtMs: 2000 }, { id: "2", type: "x", turnId: "a", startedAtMs: 3000, completedAtMs: 15000 }, { id: "3", type: "x", turnId: "b", startedAtMs: 90000 }]);
  assert.equal(took(s), 14);
  assert.equal(took(s, 95000), 19);
  assert.deepEqual([0.4, 1, 14, 200, 120, 4000].map(duration), ["under a second", "1 second", "14 seconds", "3 min 20 s", "2 min", "1 h 6 min"]);
  const base = { live: false, stopped: false, undone: false, lost: 0, secs: 14, plan: [], lines: [{ done: true }, { done: false }] };
  assert.equal(summary(base), "Done in 14 seconds, one step not done");
  assert.equal(summary({ ...base, plan: [{ status: "completed" }, { status: "pending" }] }), "1 of 2 done in 14 seconds");
  assert.equal(summary({ ...base, live: true }), "Working for 14 seconds");
  assert.equal(summary({ ...base, stopped: true }), "Stopped after 14 seconds");
  assert.equal(summary({ ...base, undone: true }), "Undone. The files were put back");
  assert.equal(summary({ ...base, undone: true, lost: 1 }), "Undone, except one file without a copy");
});
