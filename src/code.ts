// Syntax colors for code blocks and diffs. Everything returned here is escaped HTML.
import hljs from "highlight.js/lib/common";
import cmake from "highlight.js/lib/languages/cmake";
import dockerfile from "highlight.js/lib/languages/dockerfile";
import dos from "highlight.js/lib/languages/dos";
import powershell from "highlight.js/lib/languages/powershell";

for (const [name, language] of Object.entries({ cmake, dockerfile, dos, powershell })) hljs.registerLanguage(name, language);

const LONGEST = 200_000;
export const escape = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export function paint(text: string, language: string) {
  if (!language || text.length > LONGEST || !hljs.getLanguage(language)) return escape(text);
  return hljs.highlight(text, { language, ignoreIllegals: true }).value;
}

/** Colors text as a whole, then cuts it into lines, reopening any color that runs over a line end. */
export function paintLines(text: string, language: string): string[] {
  const out: string[] = [], open: string[] = [];
  let line = "";
  for (const part of paint(text, language).split(/(<span[^>]*>|<\/span>|\n)/)) {
    if (part === "\n") {
      out.push(line + "</span>".repeat(open.length));
      line = open.join("");
      continue;
    }
    if (part === "</span>") open.pop();
    else if (part.startsWith("<span")) open.push(part);
    line += part;
  }
  out.push(line);
  return out;
}

export function languageOf(path: string) {
  const name = path.split(/[\\/]/).pop()!.toLowerCase();
  if (name === "cmakelists.txt") return "cmake";
  return name.includes(".") ? name.split(".").pop()! : name;
}

/** Copy buttons sit inside rendered text that is replaced as it streams, so one listener serves them all. */
export async function copyCode(e: MouseEvent) {
  const button = (e.target as Element).closest?.<HTMLElement>(".copy");
  if (!button) return;
  const text = button.closest(".code")?.querySelector("pre")?.textContent ?? "";
  const done = await navigator.clipboard.writeText(text).then(() => true, () => false);
  button.textContent = done ? "Copied" : "Could not copy";
  setTimeout(() => (button.textContent = "Copy"), 1200);
}
