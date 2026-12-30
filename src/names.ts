// Puts names right that the speech model does not know: "Tefra" for Tephra, "chart book" for ChartBook. It takes no list of words
// (tried on 2026-12-29), so what it wrote is compared with the names that are on the screen and in the chat.

const plain = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");
/** How a word sounds, roughly: letters that sound alike are one, and all vowels are one. */
export function sound(word: string): string {
  return plain(word).normalize("NFD").replace(/\p{M}/gu, "").replace(/ph/g, "f").replace(/c(?=[eiy])/g, "s").replace(/ck|qu?|c/g, "k").replace(/x/g, "ks").replace(/z/g, "s").replace(/th/g, "t").replace(/w/g, "v")
    .replace(/(?<=[^aeiouy])h|h$/g, "").replace(/[aeiouy]+/g, "a").replace(/(.)\1+/g, "$1");
}
/** How many letters have to be changed to make one word the other. */
function changes(a: string, b: string): number {
  let row = [...Array(b.length + 1).keys()];
  for (let i = 1; i <= a.length; i++) { const next = [i]; for (let j = 1; j <= b.length; j++) next[j] = Math.min(next[j - 1] + 1, row[j] + 1, row[j - 1] + +(a[i - 1] !== b[j - 1])); row = next; }
  return row[b.length];
}

/** The names in a text: words with a capital inside a sentence, and ones with capitals or marks within, such as loadSessions. */
export function namesIn(text: string): string[] {
  const found = new Set<string>();
  for (const m of text.replace(/```[\s\S]*?```/g, " ").matchAll(/(?<=[\p{Ll}\p{N},;:)]\s+|["“(*`])(\p{Lu}[\p{L}\p{N}]{3,})/gu)) found.add(m[1]);
  for (const m of text.matchAll(/\b(\p{Ll}+\p{Lu}\p{L}+|\p{Lu}\p{Ll}+\p{Lu}\p{L}+)\b/gu)) found.add(m[1]);
  return [...found];
}

/** The words as they were heard, with names that sound the same put right. */
export function withNames(words: string, names: string[]): string {
  const known = names.filter((n) => plain(n).length >= 4), exact = new Set(known.map((n) => n.toLowerCase()));
  if (!known.length) return words;
  const parts = words.split(/(\s+)/);
  // Two or three words that are one name, such as "load sessions". Only a name that is written as several words in one.
  for (let i = 0; i < parts.length; i += 2) for (const n of [3, 2]) {
    const some = parts.slice(i, i + 2 * n - 1);
    if (some.length < 2 * n - 1 || some.slice(0, -1).some((w) => /[.,;:!?]$/.test(w))) continue;
    const name = known.find((k) => /\p{Ll}\p{Lu}/u.test(k) && plain(k) === plain(some.join("")));
    if (name) { parts.splice(i, 2 * n - 1, name + (some.at(-1)!.match(/[^\p{L}\p{N}]+$/u)?.[0] ?? "")); break; }
  }
  return parts.map((w, i) => {
    const bare = w.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "").replace(/['’]s$/, "");
    // The speech model gives a name it does not know a capital. A word without one is an ordinary word, such as "lesson".
    if (bare.length < 4 || !/^\p{Lu}/u.test(bare) || exact.has(bare.toLowerCase())) return w;
    const first = i === 0 || /[.!?]["”’)]*$/.test(parts[i - 2] ?? ""), heard = sound(bare);
    const near = known.filter((k) => sound(k) === heard).map((k) => ({ k, far: changes(plain(k), plain(bare)) })).filter((x) => x.far <= (first ? 1 : Math.max(2, Math.floor(x.k.length / 2)))).sort((a, b) => a.far - b.far);
    return near.length && (near.length === 1 || near[0].far < near[1].far) ? w.replace(bare, near[0].k) : w;
  }).join("");
}
