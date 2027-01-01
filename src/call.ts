// Whether somebody called Tephra: which words count as its name, and which moments of sound are worth reading.

/** The small model writes "He, Teffera" for "Hey Tephra". */
const GREETING = /^(?:hey|he|hi|hello|okay|ok|oh)$/;
/** What the small model may make of the name: Teffer, Temfera, Tempora, Terrphura, tougher, and "Heat effer" for "Hey Tephra". It is wide,
 *  as the large model has the last word. */
const LIKE = /^(?:hea?|hey)?(?:s?t|th|d|ch|k|p)[aeiouy]+r*[mn]?h?(?:ch|c|k)?(?:ph|f|v|p|th|t|b|gh)+[aeiou]*r+[aeiou]*(?:h|r|t|th)?$/;
/** What the large model writes for it: Tephra, Tefra, Teffra, Taphra, Tevra, Tepra. */
const NAME = /^t(?:e|a|i|ae|eh)(?:(?:ph|f)+[eo]?|v|p)r(?:ah?|uh|o)$/;
/** Over noise it writes "Hey, tempera". These are words of their own, so they count only after a greeting. */
const HAILED = /^temp[eou]ra$/;

const bare = (w: string) => w.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");
/** Where the name ends if the words begin with it, on its own or after "hey", and -1 if they do not. In the middle of a sentence somebody
 *  talks about Tephra, and "Tephra's" is no call either. The name may be written as two or three words. */
export function called(words: string, surely = true): number {
  const all = [...words.matchAll(/[\p{L}\p{N}]+(?:['’]\p{L}+)?/gu)], end = (i: number) => all[i].index + all[i][0].length;
  let from = 0;
  while (from < 2 && from < all.length && GREETING.test(bare(all[from][0]))) from++;
  let name = "";
  for (let i = from; i < Math.min(all.length, from + 3); i++) {
    if (i > from && /[^\s-]/.test(words.slice(end(i - 1), all[i].index))) break;
    name += bare(all[i][0]);
    if ((surely ? NAME : LIKE).test(name) || (from > 0 && HAILED.test(name))) return end(i);
  }
  return -1;
}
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
  let parts: Float32Array[] = [], long = 0, reads = 0, busy = false, resting = false;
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
      const over = voiced.silent >= ENDS;
      if (busy || !(over || long >= (reads ? AGAIN : FIRST))) return null;
      busy = true;
      reads = over ? 2 : reads + 1;
      return parts.slice();
    },
    /** What was read was not a call. After the second reading, or a pause, nothing is read until the voice has rested. */
    no() { busy = false; if (reads >= 2) resting = true; },
  };
}
