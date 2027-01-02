// Tells a voice from the room it is in, from one short piece of sound at a time.

const OPEN = /(?:[,:;–—-]|\b(?:and|but|or|so|because|cause|like|the|an?|to|of|for|from|in|on|at|with|that|which|if|when|while|then|than|is|are|was|were|my|your|our|their|its|it's|i'm|i|we|(?<!thank )you|they|just|um+|uh+|well|also|basically|maybe|very|really|pretty|quite|super|extremely|not|some|any|every|as|by|into|about|be|been|am|can|could|would|should|will|have|has|had|does|did|gonna|wanna|gotta|going to|want to|let's|let me|can you|we're|you're|they're|i'll|we'll|you'll))$/i;
/** Orders that are whole although they end in such a word. */
const ORDER = /^(?:please )?(?:(?:go|carry|move|come|keep) on|(?:undo|redo|do|stop|close|delete|remove|save|open|send|try|cancel|copy|keep|fix|change|repeat|read|explain|finish|leave|ignore|not) that)(?: please)?[.!]$/i;
/** Whether the words stop where a sentence would go on. The model often puts a full stop after them anyway. */
export const unfinished = (words: string) => !ORDER.test(words.trim()) && (!/[.!?。！？؟]["'”’)]*$/.test(words) || /(?:…|\.\.\.)$/.test(words) || OPEN.test(words.replace(/[.\s]+$/, "")));

/** A "Now" on its own, with which somebody begins and then thinks. All the speech models write it as "No." half the time (measured on
 *  2026-12-31), and get it right once the sentence follows. */
export const opener = (words: string) => /^(?:(?:okay|ok|and|so|alright|all right)[\s,]+)?(?:now|no)[\s.,!…]*$/i.test(words.trim());

/** Answers that are whole however quickly they are said, in the languages people mix in. */
const WHOLE = new Set(`yes yeah yep yup yab no nope nah ok okay sure right left up down back next top bottom stop wait halt pause quit go done good great fine thanks hi hey hello bye mute
  why what when where who how here there both none all one two three four five six seven eight nine ten twelve first last off more less red blue green black white a b c d
  ja nein doch gut danke weiter oui non merci si sí vale gracias sim não sì grazie nee tak nej да нет tack hai`.split(/\s+/));
/** Syllables with which an order begins and that are no order themselves. */
const SYLLABLE = /^(?:un|re|de|dis|mis|con|com|pro|pre|ex|en|em|im|sub|per|par|se|sa|su|sh|th|cl|op|ren|und|under|del|sel|max|min)$/;
/** Whether the words are what is left of one that broke off, as "Un" of "Undo that". The speech models put a full stop after it, and often write
 *  a real word instead: "On.", "Under.", "Ring." Measured on 2026-12-31: such a piece holds a voice for 2 pieces of sound at most, and whole
 *  words for 3 or more, except for a few short ones, which are all in WHOLE. `voices` is how many pieces there were, if that is known. */
export const broken = (words: string, voices = Infinity) => {
  const all = words.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
  if (!all.length || /\d/.test(words) || all.every((w) => WHOLE.has(w))) return false;
  return voices <= 2 || (all.length === 1 && (SYLLABLE.test(all[0]) || OPEN.test(all[0])));
};
/** One word on its own that is neither an answer nor an order, such as the "Only." of "Only ... one number per cell". On 2027-01-01 it went out by
 *  itself, and the rest of the sentence came as another message. */
const DO = /^(?:undo|redo|save|send|cancel|continue|resume|delete|close|open|enter|copy|paste|play|next|skip|again|repeat|start|begin|print|refresh|reload|maximize|minimize|exit|finish|submit|click|scroll|faster|slower|louder|quieter|perfect|great|nice|awesome|cool|exactly|correct|wrong|never|always|tephra|sorry|welcome|goodbye|goodnight)$/;
export const lone = (words: string) => { const all = words.toLowerCase().match(/[\p{L}\p{N}']+/gu) ?? []; return all.length === 1 && !/\d/.test(words) && !WHOLE.has(all[0]) && !DO.test(all[0]); };
/** So few words that stop in the middle are the start of a sentence somebody still thinks about: "You can ... delete this file". */
export const begun = (words: string) => unfinished(words) && (words.match(/[\p{L}\p{N}']+/gu) ?? []).length <= 3;
/** The one word that cannot wait. */
export const halts = (words: string) => /^(?:(?:no|please|ok|okay)[\s,.]+)?stop(?:[\s,.]+(?:it|that|now|please|stop))*[\s.,!]*$/i.test(words.trim());

const SOUNDS = new Set("a i the and so but ah aah aha eh er erm ha hah haha heh hm hmm hmmm huh mhm mm mmm oh ohh oof ooh oops ouch phew ugh uh um umm whoa woah wow".split(" "));
/** Whether nothing was said but sounds like "oh" or "hmm", or a single small word such as "I" that noise is often taken for. */
export const chatter = (words: string) => (words.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []).every((w) => SOUNDS.has(w));

const loudness = (sound: Float32Array) => Math.sqrt(sound.reduce((n, x) => n + x * x, 0) / sound.length);

/** Notices a short word said over Tephra's own voice: a moment louder than that voice has been so far. Returns how many of the last
 *  pieces hold it once it is over, and 0 otherwise. A longer one is a sentence, which is heard without this. */
export function above(by = 1.05) {
  let top = 0, heard = 0, burst = 0, calm = 0, peak = 0;
  return (sound: Float32Array, talking: boolean): number => {
    if (!talking) { top = heard = burst = 0; return 0; }
    const loud = loudness(sound);
    if (++heard > 8 && loud > top * by) { burst += calm + 1; calm = 0; peak = Math.max(peak, loud); return 0; }
    if (!burst) { top = Math.max(top, loud); return 0; }
    if (++calm < 2) return 0;
    const long = burst;
    // It may have been Tephra itself, so the next one has to be louder.
    top = Math.max(top, Math.min(peak, top * by));
    burst = calm = peak = 0;
    return long > 12 ? 0 : long + 6;
  };
}

/** Notices at once that somebody talks over Tephra's own voice: for 0.2 seconds clearly louder than that voice has been in the microphone. What
 *  was learned about that stays from one answer to the next. A voice that is not louder is noticed by its words, a moment later. */
export function barge(by = 1.6) {
  let own = 0, heard = 0, run = 0;
  return (sound: Float32Array, talking: boolean): boolean => {
    if (!talking) { run = 0; return false; }
    const loud = loudness(sound);
    if (++heard > 8 && loud > Math.max(own * by, 0.004)) { if (++run < 3) return false; run = 0; return true; }
    run = 0;
    own = Math.max(loud, own * 0.998);
    return false;
  };
}
/** `over` is how many times louder than the room a voice has to be, and `dips` whether its start may sink below that for a moment in a loud
 *  room, as the "ph" of "Tephra" does over a fan.
 *  How loud each piece is between this room's silence and this voice at its loudest, how many pieces ago somebody last spoke, and how many pieces held a voice. */
export function hearing(over = 3, dips = false) {
  let hush = 0.01, peak = 0.02, usual = 0, heard = 0, run = 0;
  const self = {
    level: 0, silent: 0, spoken: false, voices: 0,
    /** Whether the room is nearly as loud as the voice. */
    get loud() { return usual < hush * 12; },
    /** Returns false for the first half second, which holds the click of the key that started this. */
    take(sound: Float32Array): boolean {
      const loud = loudness(sound);
      hush = Math.min(loud, hush * 1.01 + 1e-5);
      if (++heard <= 8) return false;
      // A single knock moves the measure only a little, and speech at its usual loudness stays below the top.
      peak = Math.max(loud > peak ? peak + (loud - peak) * 0.3 : peak * 0.99, hush * 6, 0.002);
      self.level = Math.min(1, Math.max(0, (loud - hush * 2) / (peak * 1.3 - hush * 2)));
      // A voice lasts for a few pieces in a row; a key or a knock does not.
      // The bar is low, because a voice trails off at the end of a sentence, but breathing and the room stay under it.
      usual = Math.max(peak, usual * 0.999);
      run = loud > Math.max(hush * over, usual * 0.06) ? run + 1 : dips && self.loud && !self.spoken ? Math.max(0, run - 1) : 0;
      if (run >= 3) { self.silent = 0; self.spoken = true; self.voices++; } else self.silent++;
      return true;
    },
  };
  return self;
}
