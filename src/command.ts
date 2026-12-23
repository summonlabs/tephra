/** Undoes shell quoting, where one argument can be several quoted pieces in a row. */
function unquote(body: string): string {
  if (body[0] !== "'" && body[0] !== '"') return body;
  let out = "";
  for (let i = 0; i < body.length; ) {
    const q = body[i];
    if (q === "'") {
      const end = body.indexOf("'", i + 1);
      if (end < 0) return body;
      out += body.slice(i + 1, end);
      i = end + 1;
    } else if (q === '"') {
      for (i++; body[i] !== '"'; i++) {
        if (i >= body.length) return body;
        if (body[i] === "\\" && /["\\$`]/.test(body[i + 1] ?? "")) i++;
        out += body[i];
      }
      i++;
    } else if (/\s/.test(q)) return body; // more than one argument
    else { if (q === "\\") i++; out += body[i++] ?? ""; }
  }
  return out;
}

/** Codex reports the shell it used; people only care about what ran in it. */
export function plainCommand(command: string) {
  const m = command.match(/^(?:"[^"]*"|\S+?)?(?:pwsh|powershell|bash|zsh|sh|cmd)?(?:\.exe)?"?\s+(?:-NoProfile\s+)?(?:-Command|-lc|-c|\/c)\s+([\s\S]+)$/i);
  if (!m) return command;
  return unquote(m[1].trim());
}

const KINDS: [RegExp, string][] = [
  [/\b(pytest|unittest|vitest|jest|ctest)\b|\b(npm|pnpm|yarn|bun|cargo|go|dotnet|deno)( run)? test\b|node --test/i, "Running the tests"],
  [/\b(npm|pnpm|yarn|bun)( run)? build\b|\b(cargo|go|dotnet) build\b|\b(tsc|make|cmake|msbuild)\b/i, "Building the project"],
  [/\b(npm|pnpm|yarn|bun|pip|uv|cargo) (i|ci|install|add|sync)\b/i, "Installing packages"],
  [/--screenshot\b/i, "Taking a screenshot"],
  [/\b(chrome|msedge|chromium|firefox)(\.exe)?\b.*--headless|\b(playwright|puppeteer)\b/is, "Checking the page"],
  [/\b(curl|wget)(\.exe)?\b.*\s(-\w*[oO]\b|--output\b)|\b(Invoke-WebRequest|iwr|Start-BitsTransfer)\b.*-OutFile|\bgit clone\b/is, "Downloading files"],
  [/\b(curl|wget|Invoke-WebRequest|Invoke-RestMethod|iwr|irm)\b/i, "Checking a web address"],
  [/\bhttp\.server\b|\bhttp-server\b|\b(npm|pnpm|yarn|bun)( run)? (dev|start|serve)\b|\bvite\b/i, "Starting a server"],
  [/\b(Expand-Archive|Compress-Archive|tar|unzip|7z)\b/i, "Unpacking files"],
  [/\bgit (add|commit|init|checkout|switch|merge|stash|restore|reset)\b/i, "Updating git"],
  [/\b(Remove-Item|rm|del|rmdir)\b/i, "Removing files"],
  [/\b(Copy-Item|Move-Item|Rename-Item|cp|mv)\b/i, "Moving files"],
  [/\b(Set-Content|Add-Content|Out-File)\b|-replace\b/i, "Editing files"],
  [/\b(New-Item|mkdir|md)\b/i, "Making folders"],
  [/\b(Stop-Process|taskkill|kill)\b/i, "Stopping a program"],
];
const SCRIPT = /\b(?:node|python3?|py|deno run|bun|bash|pwsh|powershell)(?:\.exe)?\s+(?:-(?!c\b|e\b|-?eval\b|-?input)[\w-]+\s+)*["']?([^\s"';|]+\.(?:m?[jt]s|cjs|py|sh|ps1))\b/i;

/** What a command is doing, in plain words. The command itself is one click away. */
export function describe(command: string): string {
  const known = KINDS.find(([test]) => test.test(command));
  if (known) return known[1];
  const script = command.match(SCRIPT);
  if (script) return `Running ${script[1].split(/[\\/]/).at(-1)}`;
  if (/\b(node|python3?|py|deno|bun)(\.exe)?\s+(--?[\w-]+(=\S+)?\s+)*(-c|-e|--eval|-)(\s|$)/i.test(command)) return "Trying out some code";
  const program = command.trim().match(/^&?\s*(?:"([^"]+)"|'([^']+)'|([\w.\\/:-]+))/)?.slice(1).find(Boolean)?.split(/[\\/]/).at(-1)?.replace(/\.(exe|cmd)$/i, "") ?? "";
  if (/^(rg|grep|findstr|find|ls|dir|cat|type|gc|gci|head|tail|Get-(Content|ChildItem|Item|Location|Command)|Select-String|Test-Path|git)$/i.test(program)) return "Looking through the files";
  if (/^[a-z][\w.-]*$/.test(program)) return `Running ${program}`;
  return "Running a command";
}
