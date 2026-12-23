// What the separate checker is told, and how its verdict is read.

export type Verdict = { complete: boolean; missing: string[]; checked: string };

export const CHECKER = `You are checking another agent's finished work. You did not write it, and you do not trust its summary.
Turn the user's requests into a list of requirements. Later requests override earlier ones. Check each one against the real files, \
and run the project's own tests or build when it has them. Never edit project files.
Mark the work complete only if every requirement is met and nothing that worked before is broken. List a problem only if it is \
real and you saw evidence for it: name the file and what is wrong. Do not list style opinions, extras nobody asked for, \
or problems that were there before.`;

export const VERDICT = {
  type: "object",
  additionalProperties: false,
  required: ["complete", "missing", "checked"],
  properties: {
    complete: { type: "boolean" },
    missing: { type: "array", items: { type: "string" } },
    checked: { type: "string", description: "One short sentence: what was checked and how." },
  },
};

const cap = (text: string, max: number) =>
  text.length <= max ? text : `${text.slice(0, max)}\n[cut here: read the files for the rest]`;

export function checkPrompt(w: { requests: string[]; answer: string; commands: { command: string; exit: number | null }[]; diff: string }) {
  return [
    "The user's requests, oldest first:", ...w.requests.map((r, i) => `<request n="${i + 1}">\n${cap(r, 12000)}\n</request>`),
    "The agent's own summary:", `<summary>\n${cap(w.answer, 6000)}\n</summary>`,
    "Commands it ran:", cap(w.commands.map((c) => `[exit ${c.exit ?? "?"}] ${c.command}`).join("\n") || "none", 6000),
    "Its last changes:", `<diff>\n${cap(w.diff || "not recorded: read the files", 60000)}\n</diff>`,
    "Check the work now. Reply with only the JSON verdict: complete, missing, checked.",
  ].join("\n\n");
}

export const fixPrompt = (missing: string[]) =>
  ["Tephra's checker found unfinished work:", ...missing.map((m) => `- ${m}`), "", "Fix these, then finish."].join("\n");

export function readVerdict(text: string): Verdict | null {
  try {
    const v = JSON.parse(text.slice(text.indexOf("{"), text.lastIndexOf("}") + 1));
    const missing = Array.isArray(v.missing) ? v.missing.map(String).filter(Boolean) : [];
    // "Incomplete" with nothing named gives the agent nothing to fix.
    return { complete: v.complete === true || !missing.length, missing, checked: String(v.checked ?? "") };
  } catch {
    return null;
  }
}
