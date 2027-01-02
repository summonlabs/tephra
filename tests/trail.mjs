// Going back to earlier work, without a window: node --test tests/trail.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { forgetWork, keepWork, meantBy, readTrail, reminder, unreminded } from "../src/trail.ts";

const H = 3_600_000, T = 1_800_000_000_000;
const work = (chat, title, ago, ask, where, last = "", left = [], whole = true) => ({ chat, title, at: T - ago, ask, where, last, left, whole });
const ALL = [
  work("a", "Voice and sheets", 20 * H, "Keep filling this page with digits in pi that you know. One number per cell after the period.", "Book1 - Excel", "Rows 1 and 2 are filled, A through Z.", [], false),
  work("b", "Budget", 30 * H, "Make a small household budget and make it look nice", "Budget.xlsx - Excel", "The budget is done."),
  work("c", "Letter", 5 * H, "Write a letter to the landlord about the heating", "Document1 - Word", "The first half is written.", ["Closing words"], false),
  work("d", "Downloads", 2 * H, "Sort my downloads by date modified", "Downloads - File Explorer", "Sorted, 75 items."),
];
const chats = (text) => meantBy(text, ALL).map((w) => w.chat);

test("work is found by what the user calls it", () => {
  for (const [say, is] of [["Go back to the pi sheet.", "a"], ["Can you continue with the pi digits?", "a"], ["Let's get back to the budget.", "b"], ["Finish the letter, please.", "c"], ["Pick up the letter to the landlord where we left off", "c"], ["go back to my downloads", "d"],
    ["Go back to that document we started before", "c"], ["Can you go back to continuously working on the pi thing you started before?", "a"]]) assert.equal(chats(say)[0], is, say);
  assert.deepEqual(chats("Go back to the pi sheet."), ["a"]);
});
test("two that fit are both told", () => assert.deepEqual(chats("Go back to the sheet.").sort(), ["a", "b"]));
test("the newest is meant if nothing is named", () => { assert.deepEqual(chats("Continue where we left off."), ["d"]); assert.deepEqual(chats("Continue."), []); });
test("other words bring nothing", () => {
  for (const say of ["Open the budget.", "Delete the pi sheet.", "Go back.", "Go back to sleep.", "I like pi.", "Make a new letter.", "What is pi?", "x".repeat(401) + " go back to the pi sheet"]) assert.deepEqual(chats(say), [], say.slice(0, 40));
});
test("the reminder says where it was and is taken off again", () => {
  const r = reminder("Go back to the pi sheet.", ALL, "z", T);
  assert.match(r, /20 hours ago, in the chat "Voice and sheets".*digits in pi.*"Book1 - Excel".*broken off/s);
  assert.equal(unreminded("Go back to the pi sheet." + r), "Go back to the pi sheet.");
  assert.doesNotMatch(reminder("Go back to the pi sheet.", ALL, "a", T), /in the chat/);
  assert.match(reminder("Finish the letter", ALL, "c", T), /Left to do: Closing words/);
  assert.equal(reminder("Hello", ALL, "a", T), "");
});
test("more about the same window is the same work, and a deleted chat is forgotten", () => {
  const s = {};
  keepWork(s, work("a", "T", 3000, "Fill in pi", "Book1 - Excel"));
  keepWork(s, work("a", "T", 2000, "One number per cell", "Book1 - Excel", "Row 2"));
  keepWork(s, work("b", "U", 1000, "Mail Tom", "Mail"));
  assert.deepEqual(readTrail(s).map((w) => [w.chat, w.ask, w.last]), [["a", "Fill in pi / One number per cell", "Row 2"], ["b", "Mail Tom", ""]]);
  forgetWork(s, "a");
  assert.deepEqual(readTrail(s).map((w) => w.chat), ["b"]);
  assert.deepEqual(readTrail({ trail: "{broken" }), []);
  for (let n = 0; n < 100; n++) keepWork(s, work(`c${n}`, "", 0, "x", "y"));
  assert.equal(readTrail(s).length, 80);
});

test("the volume is told of where it is meant", async () => {
  const { hint, unhinted } = await import("../src/hints.ts");
  for (const say of ["Increase system volume to eighteen.", "Mute the PC", "Can you increase, the PC system volume to, ten?"]) { assert.match(hint(say), /volume 18/); assert.equal(unhinted(say + hint(say)), say); }
  for (const say of ["Turn up your volume", "Lower the volume of the video", "Open my mail", "talk back volume to 50"]) assert.equal(hint(say), "", say);
});

test("the window is read out of an answer", async () => {
  const { whereIn } = await import("../src/trail.ts"), said = "You work in Book1 - Excel. Window in front, which gets the keys: Book1 - Excel";
  for (const all of [[{ type: "text", text: said }], [{ type: "text", text: JSON.stringify({ content: [{ type: "text", text: said }] }) }], [{ type: "text", text: said + ". A dialog of it is open over it" }], [{ type: "text", text: said + "\nmore" }]]) assert.equal(whereIn(JSON.stringify(all)), "Book1 - Excel");
  assert.equal(whereIn("[]"), "");
});

test("between two steps only what is done is read aloud", async () => {
  const { outcome } = await import("../src/echo.ts");
  for (const no of ["Opening Firefox from your taskbar — first checking what's on screen.", "Found Firefox pinned on the taskbar — clicking it now.", "Yes — I'll type into the box. First I'll focus that field so the text goes there, not into Firefox.", "Maximizing Firefox now.", "Got it — volume to 14%, and Firefox is still to do. Setting the volume first."]) assert.equal(outcome(no), "", no);
  assert.equal(outcome("PC volume is now 14% (was 6%). Now opening Firefox."), "PC volume is now 14% (was 6%).");
  assert.equal(outcome("Done — saving the next one."), "Done.");
});
