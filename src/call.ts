// Whether somebody called Tephra: which words count as its name, and which moments of sound are worth reading.

/** The small model writes "He, Teffera" for "Hey Tephra". */
const GREETING = /^(?:hey|he|hi|hello|okay|ok|oh|ok(?:ie|ey|ai|eh)|k|kay)$/;
/** An okay as both models write a quick one: "Okie Tefra", "Okai Teffera", "K. Tepra", "K Tefra". */
const OKAY = /^(?:ok(?:ay|ie|ey|ai|eh)?|k|kay)$/;
/** What the small model may make of the name: Teffer, Temfera, Tempora, Terrphura, tougher, and "Heat effer" for "Hey Tephra". It is wide,
 *  as the large model has the last word. */
const LIKE = /^(?:hea?|hey)?(?:s?t|th|d|ch|k|p)[aeiouy]+r*[mn]?h?(?:ch|c|k)?(?:ph|f|v|p|th|t|b|gh)+[aeiou]*r+[aeiou]*(?:h|r|t|th)?$/;
/** What the large model writes for it: Tephra, Tefra, Teffra, Taphra, Tevra, Tepra. */
const NAME = /^t(?:e|a|i|ae|eh)(?:(?:ph|f)+[eo]?|v|p)r(?:ah?|uh|o)$/;
/** Over noise it writes "Hey, tempera". These are words of their own, so they count only after a greeting. */
const HAILED = /^temp[eou]ra$/;
/** "Hey Tephra" in one breath, as the large model writes it: "Hey Devra", "Hey Dephra", "Hey, Nefra", "Hey Ephra", "Hey Defer". "Hey Deborah" is what it
 *  writes for Debra and Deborah, so that is no call. */
const HEYED = /^(?:[tdnj][ae]y?(?:(?:ph|f)+[eo]?|v|p)r(?:ah?|uh|o)?|e(?:ph|f)+rah?)$/;
/** After "okay", as the large model writes it: "Okay Defra", "Okay, Deferra", "Okay, Dephra", "Okay, Tefer", "Okay, Deathra", "Okay, Defa". Not
 *  "defer", which people do say after an okay. */
const OKAYED = /^(?:[tdnj][ae]y?(?:(?:ph|f)+e?|v)rr?(?:ah?|uh)|e(?:ph|f)+rah?|t[ae](?:ph|f)+er|[td]ea?thra|[td]e(?:ph|f)+a)$/;
/** "Okay Tephra" with a swallowed o, "Kate Ephra", "Katefra", "Kate Afra", "Katefer", or run together with it: "O Kitefra", "Oh kid Efra", "Okidaphra",
 *  "A ketefra", "A K Tefra". */
const KATE = /^(?:k(?:ay|a|ey)?(?:te?|d)?[ae](?:ph|f)+rah?|(?:[ao]h?)?k[aeiy]{0,2}(?:[td]+[aei]{1,2}(?:(?:ph|f)+e?|p)r(?:ah?|uh)|t+[aei]{1,2}(?:ph|f)+er))$/;
/** The same by the small one, which puts anything before it: "A gate-heiferer", "Bookade ephra", "Bill K. Teffer", "Pocate after", "A ketifer".
 *  Only for asking the large one: "Get a file" looks like it too, and must not lose its first word. */
const OKAYISH = /^[a-z]{0,5}?[kgc][aeiy]{0,3}[td]+e?h?[aeiouy]{1,4}[rn]?(?:ph|f|v|p)/;
/** The same as one word, or as a word before a name: "Hetephra", "Atefra", "Hidephra", "Hit Ephra", "8 Ephraim". None of them is a word. */
const BREATH = /^(?:h?[aei]y?[td][aei](?:(?:ph|f)+o?|v)rah?|(?:8|eight|h?[aei]{1,2}[td]e?)e(?:(?:ph|f)+|v)ra(?:h|im)?)$/;
/** And by the small one: "Adafra", "Hate afrah", "Tateffer", "Peterphrah", "8th of her", "I differ". Judged by its first letters, over all gaps. */
const BREATHED = /^(?:(?:h|k|p|t|f|c)?(?:[aeiouy]{1,3}|eigh)(?:t|d|th|ch|k)+|[hkpt]?t)(?:h|y)?[aeiouy]{1,4}[rn]?[dkt]?(?:h|u|e)?(?:ph|f|v|m?p)/;

const bare = (w: string) => w.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");
/** Where the name ends if the words begin with it, on its own or after "hey", and -1 if they do not. In the middle of a sentence somebody
 *  talks about Tephra, and "Tephra's" is no call either. The name may be written as two or three words. */
export function called(words: string, surely = true): number {
  const all = [...words.matchAll(/[\p{L}\p{N}]+(?:['’]\p{L}+)?/gu)], end = (i: number) => all[i].index + all[i][0].length;
  let from = 0;
  while (from < 2 && from < all.length && GREETING.test(bare(all[from][0]))) from++;
  const greeted = from ? bare(all[from - 1][0]) : "", okay = OKAY.test(greeted);
  if (!surely && ((from && from < all.length && (greeted === "hey" || okay)) || BREATHED.test(bare(all.slice(0, 4).map((w) => w[0]).join("")).replace(/^80/, "eighty").replace(/^8/, "eight")))) return end(Math.min(from, all.length - 1));
  let name = "";
  for (let i = from; i < Math.min(all.length, from + 3); i++) {
    if (i > from && /[^\s-]/.test(words.slice(end(i - 1), all[i].index))) break;
    name += bare(all[i][0]);
    if ((surely ? NAME : LIKE).test(name) || (from > 0 && HAILED.test(name)) || (surely && (from ? /^hey?$/.test(greeted) && HEYED.test(name) || okay && OKAYED.test(name) : BREATH.test(name)))) return end(i);
  }
  name = "";
  if (surely) for (let i = 0; i < Math.min(all.length, 4); i++) {
    if (i && /[^\s-]/.test(words.slice(end(i - 1), all[i].index))) break;
    if (KATE.test(name += bare(all[i][0]))) return end(i);
  }
  return -1;
}
/** Whether the large model is to read it as well, by what the small one wrote. In a loud room the small one understands little. */
export const worth = (words: string, loud = false) => loud || !/[\p{L}\p{N}]/u.test(words) || called(words, false) >= 0 || OKAYISH.test(bare(words.match(/[\p{L}\p{N}]+/gu)!.slice(0, 4).join("")));
/** Whether so far there is only a greeting, or one and a scrap of a word: "Okay, 10." The name may follow after a breath: "Okay, Tephra, stop".
 *  The small model often writes nothing for a lone "Okay", and in a loud room it is not asked, so what the large one wrote counts as well. */
export const greets = (words: string, sure = ""): boolean => { const all = words.match(/[\p{L}\p{N}]+/gu)?.map(bare) ?? []; return !!all.length && all.length <= 2 && (all[0] === "hey" || OKAY.test(all[0])) && (all[1]?.length ?? 0) <= 4 || (!!sure && !/^\W*hey/i.test(sure) && greets(sure)); };
/** What was said after the name. */
export function withoutCall(words: string): string {
  const end = Math.max(called(words), called(words, false));
  return end < 0 ? words : words.slice(end).replace(/^[^\p{L}\p{N}"“(¿¡]+/u, "").replace(/^\p{Ll}/u, (c) => c.toUpperCase());
}

/** In pieces of 64 milliseconds: how much is kept from before a voice, when its start is read, and read once more if the name was cut off, how
 *  long a pause ends what was said, and how long one has to be before the next words can be a call. */
/** A call often comes over a fan or music. A wrong guess costs only a reading, so a voice counts sooner than while hands-free. */
export const CALLS = 1.6;
const BEFORE = 8, FIRST = 24, AGAIN = 40, ENDS = 5, REST = 8;
type Hearing = { spoken: boolean; silent: number; take(sound: Float32Array): boolean };

/** Finds the starts of what is said. Only these are ever read, so talk and videos cost little, and the rest is forgotten at once. */
export function starts(voiced: Hearing) {
  let parts: Float32Array[] = [], long = 0, reads = 0, busy = false, resting = false, breath = false;
  return {
    /** All that was heard since shortly before the voice began. */
    get parts() { return parts; },
    /** Takes a piece of sound, and returns what is to be read now, if anything. `no` has to follow if it was not a call. */
    take(sound: Float32Array): Float32Array[] | null {
      parts.push(sound);
      voiced.take(sound);
      if (resting && voiced.silent >= REST) { resting = voiced.spoken = false; long = reads = 0; }
      if (resting || !voiced.spoken) { parts = parts.slice(-BEFORE); return null; }
      long++;
      // After "Okay," the next word is waited for, a second and a half at most.
      if (breath) { if (voiced.silent && voiced.silent < 24) return null; breath = false; if (voiced.silent) { resting = true; return null; } reads = 1; long = AGAIN - FIRST; }
      const over = voiced.silent >= ENDS;
      if (busy || !(over || long >= (reads ? AGAIN : FIRST))) return null;
      busy = true;
      reads = over ? 2 : reads + 1;
      return parts.slice();
    },
    /** What was read was not a call. After the second reading, or a pause, nothing is read until the voice has rested, unless only a greeting was
     *  said so far. */
    no(greeting = false) { busy = false; if (greeting && voiced.silent && reads <= 2) breath = true; else if (reads >= 2) resting = true; },
  };
}
