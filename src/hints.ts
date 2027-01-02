// A way the model does not think of by itself, told with the message it is for. The descriptions of the tools stay as they are, as every job
// reads them. No imports, so tests/trail.mjs can run it.
const MARK = "\n\n[Tephra: ";
/** On 2027-01-01 "Increase system volume to eighteen" took four scripts and 14 seconds. */
export const hint = (text: string) => text.length < 300 && /\b(?:volume|mute|unmute)\b/i.test(text) && !/\b(?:your|talk ?back|voice|of (?:the )?(?:video|song|page|game)|in (?:the )?(?:settings|game))\b/i.test(text)
  ? `${MARK}the volume of this PC is set with the tool press and no window, for example keys "volume 18", "volume +10" or "mute". It needs no script.]` : "";
export const unhinted = (text: string) => { const at = text.indexOf(MARK); return at < 0 ? text : text.slice(0, at); };
