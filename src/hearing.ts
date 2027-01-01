// Tells a voice from the room it is in, from one short piece of sound at a time.

const OPEN = /(?:[,:;–—-]|\b(?:and|but|or|so|because|cause|like|the|an?|to|of|for|from|in|on|at|with|that|which|if|when|while|then|than|is|are|was|were|my|your|our|their|its|it's|i'm|i|we|(?<!thank )you|they|just|um+|uh+|well|also|basically|maybe|very|really|pretty|quite|super|extremely|not|some|any|every|as|by|into|about|be|been|am|can|could|would|should|will|have|has|had|does|did|gonna|wanna|gotta|going to|want to|let's|let me|can you|we're|you're|they're|i'll|we'll|you'll))$/i;
/** Whether the words stop where a sentence would go on. The model often puts a full stop after them anyway. */
export const unfinished = (words: string) => !/[.!?。！？؟]["'”’)]*$/.test(words) || /(?:…|\.\.\.)$/.test(words) || OPEN.test(words.replace(/[.\s]+$/, ""));

/** A "Now" on its own, with which somebody begins and then thinks. All the speech models write it as "No." half the time (measured on
 *  2026-12-31), and get it right once the sentence follows. */
export const opener = (words: string) => /^(?:(?:okay|ok|and|so|alright|all right)[\s,]+)?(?:now|no)[\s.,!…]*$/i.test(words.trim());

const SOUNDS = new Set("a i the and so but ah aah aha eh er erm ha hah haha heh hm hmm hmmm huh mhm mm mmm oh ohh oof ooh oops ouch phew ugh uh um umm whoa woah wow".split(" "));
/** Whether nothing was said but sounds like "oh" or "hmm", or a single small word such as "I" that noise is often taken for. */
export const chatter = (words: string) => (words.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []).every((w) => SOUNDS.has(w));

/** How loud each piece is between this room's silence and this voice at its loudest, how many pieces ago somebody last spoke, and how many pieces held a voice. */
export function hearing() {
  let hush = 0.01, peak = 0.02, usual = 0, heard = 0, run = 0;
  const self = {
    level: 0, silent: 0, spoken: false, voices: 0,
    /** Returns false for the first half second, which holds the click of the key that started this. */
    take(sound: Float32Array): boolean {
      const loud = Math.sqrt(sound.reduce((n, x) => n + x * x, 0) / sound.length);
      hush = Math.min(loud, hush * 1.01 + 1e-5);
      if (++heard <= 8) return false;
      // A single knock moves the measure only a little, and speech at its usual loudness stays below the top.
      peak = Math.max(loud > peak ? peak + (loud - peak) * 0.3 : peak * 0.99, hush * 6, 0.002);
      self.level = Math.min(1, Math.max(0, (loud - hush * 2) / (peak * 1.3 - hush * 2)));
      // A voice lasts for a few pieces in a row; a key or a knock does not.
      // The bar is low, because a voice trails off at the end of a sentence, but breathing and the room stay under it.
      usual = Math.max(peak, usual * 0.999);
      run = loud > Math.max(hush * 3, usual * 0.06) ? run + 1 : 0;
      if (run >= 3) { self.silent = 0; self.spoken = true; self.voices++; } else self.silent++;
      return true;
    },
  };
  return self;
}
