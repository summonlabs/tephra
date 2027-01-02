// What the user wants later: "when you have some free time, can you ...". A model says yes, goes on with its work and forgets it, even where
// the summary of the chat still tells of it. So Tephra keeps it until it is done or forgotten. No imports, so tests/wish.mjs can run it.
// A wish that is missed is as before. One that is none would be a line nobody asked for, so the rules take only what is plainly a request.

/** Words before a request that are not part of it. */
const LEAD = /^(?:(?:and|also|oh|ok|okay|so|then|but|hey|well|yes|yeah|no|great|perfect|thanks|thank you|by the way|btw|one more thing|maybe|please)\b[\s,.:!-]*|[\s,;:.-]+)+/i;
const THING = "(?:that|this|it|everything|all (?:of )?(?:that|this)|(?:the|your|my) [\\w-]+(?: [\\w-]+)?)";
/** Free time, wherever it stands in the sentence. */
const TIME = /\b(?:when(?:ever)?|once|if|as soon as) (?:you(?:'ve| have| get| got| find)(?: got)?|there(?:'s| is)) (?:(?:some|any|a|a bit of|a little|a few) )?(?:(?:free|spare|extra|quiet) )?(?:time|moments?|minutes?|seconds?|chance)\b(?: later)?|\b(?:when(?:ever)?|once|if|as soon as) you(?:'re| are) (?:free|idle|bored)\b|\bat some point\b|\bsometime\b|(?<=\b(?:can|could|would|will) you )later\b/i;
/** The end of the work under way. In the message that begins the work this is only its order, and the model has all of it before it. */
const DONE = new RegExp(`\\b(?:when(?:ever)?|once|as soon as|after) (?:you(?:'re| are) (?:all |completely )?(?:done|finished|through)(?: (?:with|doing) ${THING})?|you(?:'ve| have)? finish(?:ed)?(?: (?:with )?${THING})?|(?:that|this|it|everything|all (?:of )?(?:that|this))(?:'s| is) (?:all )?(?:done|finished|over))(?![\\w'-])`, "i");
const LATER = "(?:(?:a (?:bit|little|while) )?later(?: on| today| tonight)?|in a (?:bit|while))", NEXT = "(?:after that|after this|afterwards?)";
/** These mean nothing in the middle of a sentence, so they count at its start, before a request, and at its end. */
const starts = (t: string) => new RegExp(`^${t}(?=,|\\s)`, "i");
const ends = (t: string) => new RegExp(`(?<!\\b(?:for|or|until|till|than|and|you|ya|any|much|no|not|from|(?:second|minute|hour|day|week|month|year)s?) )\\b${t}(?=[\\s,]*(?:please|thanks|thank you|though|too|as well|okay|ok|if you can)?[\\s,.!?]*$)`, "i");

const ASKS = /^(?:(?:can|could|will|would) you|please|you (?:can|could|may|should|must|need to|have to)|i (?:want|need) you to|i(?:'d| would) like you to)(?: (?:please|maybe|also|just|quickly|then))*[\s,]+/i;
/** What belongs to the work under way or to the talk, and is nothing to do later. */
const TALK = /^(?:tell|let (?:me|us) know|say|stop|ask|answer|report|talk|speak|discuss|try|wait|continue|go on|keep|come|be|have|need|want|know|think|see|remember|like|feel|notify|ping|not)\b/i;
/** A request without "can you" begins with one of these. */
const VERBS = /^(?:let's |make sure )?(?:add|archive|arrange|back up|book|build|buy|change|check|clean|clear|close|collect|compare|convert|copy|create|cut|delete|do|download|draft|draw|edit|email|empty|explain|export|fill|find|finish|fix|get|give|go|group|help|import|install|list|look|make|mark|merge|minimize|maximize|mount|move|mute|open|order|organi[sz]e|paste|pause|pin|play|post|prepare|print|put|read|record|remove|rename|reply|research|resize|restart|restore|review|rewrite|run|save|scan|schedule|search|send|set|share|show|shut|sort|start|summari[sz]e|switch|take|test|tidy|translate|turn|type|uninstall|unpin|update|upload|use|watch|write)\b/i;
const REMIND = /^(?:(?:can|could|will|would) you (?:please )?)?(?:remind me(?: later| again)? (?:to|about|that)|(?:don't|do not|never) let me forget(?: to| about| that)?) /i, FORGET = /^(?:don't|do not) forget to /i, ABOUT = /^(?:don't|do not) forget about /i;

const STOP = new Set("the and then that this these those with for from into onto some any all can could would will you your please make sure have has had get got put set also just want need like let lets them they its our out off one too not are was were been there here what when which who how now new me my see look use done do go it is to in on of at as an if so up by be or we us no again back thing things something everything".split(" "));
/** The words that tell one wish from another, without their endings. */
const keys = (text: string) => new Set((text.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []).filter((w) => w.length > 1 && !STOP.has(w))
  .map((w) => (w.length > 4 ? w.replace(/(?:ied|ies|y)$/, "i").replace(/(?:([^aeiou])\1)?(?:ing|ed|es|s|e)$/, "$1") : w.replace(/(?<=..)[es]$/, ""))));

const plain = (text: string) => text.replace(/[’‘`]/g, "'");
const sentences = (text: string) => plain(text).split(/(?<=[.!?])\s+|\n+/).map((s) => s.trim()).filter(Boolean);
/** The request in these words, or nothing. */
function asked(words: string): string {
  const said = words.replace(LEAD, "").replace(/\s+/g, " ").replace(/ (?=[,.?!])/g, "").replace(/,+(?=[,.?!])/g, "").replace(/[\s,;]+$/, "").trim();
  const what = said.replace(ASKS, ""), free = what !== said || VERBS.test(said);
  return free && !TALK.test(what) && keys(what).size ? said.charAt(0).toUpperCase() + said.slice(1) : "";
}

/** What a message wants later, as requests that can be sent just so. `during` is for one that came while the model worked. */
export function wishesIn(text: string, during: boolean): string[] {
  // Nobody says that much. It is a text that was put in, and its sentences are not meant for now or later.
  if (text.length > 3000) return [];
  const out = sentences(text).map((whole) => {
    const s = whole.replace(LEAD, "");
    if (s.length > 400) return "";
    if (REMIND.test(s) || (ABOUT.test(s) && during)) return keys(s.replace(REMIND, "").replace(ABOUT, "")).size ? s.charAt(0).toUpperCase() + s.slice(1) : "";
    const hit = [TIME, starts(LATER), ends(LATER), ...(during ? [DONE, starts(NEXT), ends(NEXT)] : [])].map((r) => r.exec(s)).find(Boolean);
    if (!hit) return FORGET.test(s) && during ? asked(s.replace(FORGET, "")) : "";
    const before = s.slice(0, hit.index).replace(FORGET, ""), after = s.slice(hit.index + hit[0].length);
    // "Open the mail, and when you have time sort the folder" wants only the second later.
    const apart = /(?:\b(?:and|then|but|also)|[,;:-])\s*$/i.test(before) && /\w/.test(after) ? asked(after) : "";
    const last = /\w/.test(after) ? "" : asked(before.split(/[,;]\s*(?:and|but)\s/i).at(-1)! + after);
    return apart || last || asked(before + after);
  });
  return [...new Set(out.filter(Boolean))];
}

/** What the user has to do and only wants to be told. */
export const isReminder = (wish: string) => REMIND.test(wish);

/** A step of a turn, as far as it matters here. */
export type Step = { type: string; text: string };
/** What only promises, asks or failed is not done. */
const OPEN = /\b(?:i'll|i will|will|going to|gonna|later|next(?! to)|after|afterwards|once|when|until|noted|let me|not|cannot|unable|failed|still|yet|shall|should|want me|would you|if you|before|remember|remind|reminder|forget|left to do)\b|n't\b|\?\s*$/i;
/** Whether one paragraph of the model tells that the wish is done. Nearly all it is about has to be in it: a wish that is still shown costs
 * a click, and one taken for done is forgotten again. */
function tells(text: string, wish: string): boolean {
  const reminder = isReminder(wish), want = keys(wish.replace(REMIND, "").replace(ABOUT, "").replace(ASKS, ""));
  const have = new Set<string>();
  // A summary holds the wish word for word, and that is no news of it.
  for (const s of sentences(text)) for (const part of s.includes(wish.slice(1)) ? [] : s.split(/;|\s[—–-]\s/))
    if (!(reminder ? /\b(?:i'll|i will|noted|later|when)\b/i : OPEN).test(part)) for (const k of keys(part)) if (want.has(k)) have.add(k);
  return want.size > 0 && have.size >= (want.size < 4 ? want.size : Math.ceil(want.size * 0.6));
}

/** The wishes that are still open after a turn. `steps` are those of that turn, `ticked` the points of its list that are done. */
export function openAfter(wishes: string[], steps: Step[], completed: boolean, ticked: string[] = []): string[] {
  const asks = steps.flatMap((s, n) => (s.type === "userMessage" ? [{ n, text: s.text }] : []));
  const worked = steps.some((s) => !["userMessage", "agentMessage", "reasoning", "contextCompaction"].includes(s.type));
  return wishes.filter((w) => {
    // The turn was about nothing else: the button was pressed, or the wish was all there was to do.
    if (completed && !isReminder(w) && asks.length && plain(asks[0].text).trim() === w) return false;
    if (completed && worked && asks.length === 1 && sentences(asks[0].text).filter((s) => s.replace(LEAD, "")).length === 1 && wishesIn(asks[0].text, true).includes(w)) return false;
    const from = asks.findLast((a) => wishesIn(a.text, true).includes(w))?.n ?? -1;
    return ![...steps.slice(from + 1).filter((s) => s.type === "agentMessage").map((s) => s.text), ...ticked].some((t) => t.split(/\n+/).some((line) => tells(line, w)));
  });
}

const place = (chat: string) => `wishes/${chat}`;
type Store = Record<string, any>;
/** Kept beside the chat and not in it, so neither a summary nor a restart takes them. */
export const readWishes = (store: Store, chat: string): string[] => { try { const w = JSON.parse(store[place(chat)] ?? "[]"); return Array.isArray(w) ? w.filter((x) => typeof x === "string") : []; } catch { return []; } };
export function keepWishes(store: Store, chat: string, wishes: string[]) { if (wishes.length) store[place(chat)] = JSON.stringify(wishes); else delete store[place(chat)]; }
