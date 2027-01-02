// Wishes for later, without a window: node --test tests/wish.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { keepWishes, openAfter, readWishes, wishesIn } from "../src/wish.ts";

// What is said while the model works, and the wish that is kept of it.
const WISHES = [
  ["And when you have some free time, can you go into the settings and then make sure the clock is visible on the lower left of the second monitor, please?", "Can you go into the settings and then make sure the clock is visible on the lower left of the second monitor, please?"],
  ["When you're done, close Excel.", "Close Excel."],
  ["when you’re done with that, open the mail", "Open the mail"],
  ["Once you are finished, can you sort my downloads?", "Can you sort my downloads?"],
  ["When you have a moment, please rename the pictures.", "Rename the pictures."],
  ["Can you check the printer when you get a chance?", "Can you check the printer?"],
  ["Could you, when you have time, back up the photos?", "Back up the photos?"],
  ["Empty the recycle bin later.", "Empty the recycle bin."],
  ["Later, can you turn on the dark mode?", "Can you turn on the dark mode?"],
  ["Can you look at the budget later on, please?", "Can you look at the budget, please?"],
  ["After that, write a letter to the landlord.", "Write a letter to the landlord."],
  ["Thanks. And after that can you play some music?", "Can you play some music?"],
  ["Update the website afterwards.", "Update the website."],
  ["At some point I want you to clean up the desktop.", "I want you to clean up the desktop."],
  ["You should update the drivers at some point.", "You should update the drivers."],
  ["Remind me to call the dentist.", "Remind me to call the dentist."],
  ["Oh, and can you remind me about the tax papers?", "Can you remind me about the tax papers?"],
  ["Don't let me forget to water the plants.", "Don't let me forget to water the plants."],
  ["Don't forget to save it as a PDF.", "Save it as a PDF."],
  ["Also don't forget to mute the speakers later.", "Mute the speakers."],
  ["Great. If you have time, compare both lists.", "Compare both lists."],
  ["Make the title bigger, and when you have a minute fix the footer.", "Fix the footer."],
  ["The chart looks good, and once that's done, delete the old sheet.", "Delete the old sheet."],
  ["Whenever you're free, I'd like you to research new keyboards.", "I'd like you to research new keyboards."],
];
const NONE = [
  "See you later!", "I'll do that later.", "Sooner or later it breaks.", "Later versions need more memory.", "Talk to you later.", "Save it for later.",
  "Do it later.", "You can do that later.", "Tell me when you're done.", "Let me know once you have finished the report.", "What happened after that?",
  "Two minutes later it crashed.", "After that it worked again.", "I would like to go to Japan at some point.", "At some point the file got lost.", "Is there a later train?",
  "Ask me again later.", "Please try again later.", "When you're done the light goes off by itself.", "I don't have time later.", "Will you need the file later?",
  "Open the second one.", "Did you forget to save it?", "I always forget to eat.", "Remind me what the plan was.", "When do you have time?", "No later than Friday.",
  "We can look at the rest later.", "Keep going and stop when you're done.", "The song is called See You Later, play it.", "Thank you.", "Once upon a time there was a fox.",
];
test("plain wishes for later are kept, without the words about the time", () => {
  for (const [said, wish] of WISHES) assert.deepEqual(wishesIn(said, true), [wish], said);
});
test("what only sounds like one is none", () => {
  for (const said of NONE) for (const during of [true, false]) assert.deepEqual(wishesIn(said, during), [], said);
});
test("in the message that begins the work, its order is no wish for later", () => {
  assert.deepEqual(wishesIn("Fill in the form. When you're done, close the window. Don't forget to sign it.", false), []);
  assert.deepEqual(wishesIn("Fill in the form. When you have time, sort the downloads.", false), ["Sort the downloads."]);
  assert.deepEqual(wishesIn(`${"Some long text that was put in. ".repeat(100)}Close it later.`, true), []);
});

const you = (text) => ({ type: "userMessage", text }), model = (text) => ({ type: "agentMessage", text }), click = { type: "mcpToolCall", text: "" };
const CLOCK = WISHES[0][0], W = WISHES[0][1];
test("a yes, other work and a summary do not count as done", () => {
  const steps = [you("Draw the charts."), click, you(CLOCK), model("Noted — after the charts, I'll make the clock visible on the lower left of the second monitor."), click,
    { type: "contextCompaction", text: "" }, model(`WISHES: "${CLOCK}"`), model("Done — the charts are in the new file, which is open on the second monitor.")];
  assert.deepEqual(openAfter([W], steps, true), [W]);
  for (const t of ["I couldn't make the clock visible on the lower left of the second monitor.", "Shall I make the clock visible on the lower left of the second monitor now?"]) assert.deepEqual(openAfter([W], [you("Go on"), click, model(t)], true), [W], t);
  assert.deepEqual(openAfter(["Clean up the downloads folder."], [you("Write it."), click, model("The report is in the folder Downloads.")], true), ["Clean up the downloads folder."]);
});
test("a long answer does not settle a wish with words from all over it", () => {
  const long = "The settings of the printer are right.\nThe clock in the table runs from left to right.\nA row is visible for each month.\nThe lower half is on the second page.\nThe file is open on the monitor.";
  assert.deepEqual(openAfter([W], [you("Go on"), click, model(long)], true), [W]);
});
test("what was done at once, or in a later turn, is not brought up", () => {
  const did = model("Done — the newest file is open, and the clock is now visible on the lower left of the second monitor.");
  assert.deepEqual(openAfter([W], [you("Draw the charts."), you(CLOCK), click, did], true), []);
  assert.deepEqual(openAfter([W], [you("You forgot the clock."), click, did], true), []);
  assert.deepEqual(openAfter(["Close Excel."], [you("Draw it."), you("When you're done, close Excel."), click, model("The chart is drawn and Excel is closed.")], true), []);
  assert.deepEqual(openAfter(["Sort my downloads."], [you("Go on"), click, model("Done.")], true, ["Sort the downloads"]), []);
  // What the model told before the wish was said is not about it.
  assert.deepEqual(openAfter(["Close Excel."], [you("Draw it."), model("Excel is closed."), you("When you're done, close Excel."), model("The chart is drawn.")], true), ["Close Excel."]);
});
test("a turn about nothing but the wish settles it, if it came to its end", () => {
  const all = [you("When you have a moment, open the mail."), click, model("Done.")];
  assert.deepEqual(openAfter(["Open the mail."], all, true), []);
  assert.deepEqual(openAfter(["Open the mail."], all, false), ["Open the mail."]);
  assert.deepEqual(openAfter(["Open the mail."], [all[0], model("Sure, later.")], true), ["Open the mail."]);
  // The button sends the wish itself.
  assert.deepEqual(openAfter(["Open the mail.", "Close Excel."], [you("Open the mail."), click, model("Done.")], true), ["Close Excel."]);
});
test("a reminder is settled once the model gave it, not when it agreed to", () => {
  const w = "Remind me to call the dentist.";
  assert.deepEqual(openAfter([w], [you("Go on"), you(w), model("I'll remind you to call the dentist.")], true), [w]);
  assert.deepEqual(openAfter([w], [you("Go on"), you(w), model("The list is finished. Don't forget to call the dentist.")], true), []);
});
test("wishes are there after a restart, each in its chat, and gone once settled", () => {
  const disk = {};
  keepWishes(disk, "a", [W, "Close Excel."]);
  keepWishes(disk, "b", ["Open the mail."]);
  const again = JSON.parse(JSON.stringify(disk));
  assert.deepEqual([readWishes(again, "a"), readWishes(again, "b"), readWishes(again, "c")], [[W, "Close Excel."], ["Open the mail."], []]);
  keepWishes(again, "b", []);
  assert.deepEqual(Object.keys(again), ["wishes/a"]);
  assert.deepEqual(readWishes({ "wishes/a": "{broken" }, "a"), []);
});
