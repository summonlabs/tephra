// Tells the user's words from Tephra's own voice, which a microphone without headphones hears as well.
const bare = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");

/** What was heard without the stretches that Tephra itself just said. A stretch is three words or more in the same order, or all that was heard. */
export function withoutEcho(heard: string, said: string): string {
  const words = heard.split(/\s+/).filter(Boolean), mine = said.split(/\s+/).map(bare).filter(Boolean);
  if (!mine.length) return heard;
  const keep: string[] = [];
  for (let i = 0; i < words.length;) {
    let best = 0;
    for (let j = 0; j < mine.length; j++) {
      let n = 0;
      while (i + n < words.length && j + n < mine.length && bare(words[i + n]) === mine[j + n]) n++;
      best = Math.max(best, n);
    }
    if (best >= 3 || (best && best === words.length)) i += best; else keep.push(words[i++]);
  }
  // A single misheard word between two of those stretches is no message either.
  return keep.length * 4 <= words.length && keep.length < words.length ? "" : keep.join(" ");
}

/** An answer as it is read aloud: without marks, code and links, and no longer than a few sentences. */
export function aloud(text: string, most = 320): string {
  const plain = text.replace(/```[\s\S]*?(?:```|$)/g, " ").replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/https?:\/\/\S+/g, " ").replace(/^\s*(?:[-*+]|\d+\.|#+|>)\s+/gm, "").replace(/[*_`~|#]+/g, "")
    .replace(/\p{Extended_Pictographic}\uFE0F?/gu, "").replace(/\s*\n+\s*/g, ". ").replace(/([.!?:,;])\s*\.(?=\s|$)/g, "$1").replace(/\s+/g, " ").trim();
  if (plain.length <= most) return plain;
  const cut = plain.slice(0, most), end = Math.max(cut.lastIndexOf(". "), cut.lastIndexOf("! "), cut.lastIndexOf("? "));
  return end > 60 ? cut.slice(0, end + 1) : `${cut.slice(0, cut.lastIndexOf(" "))}…`;
}
