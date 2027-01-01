// What a model may do while nobody is there. A scheduled task never sends, buys, pays or deletes by itself: such a step is not
// done, and waits in the chat for the user. For commands it goes by what is known to be harmless and not by what is known to be
// dangerous, so that something nobody thought of waits as well. Nothing is imported here, so that it can be tried without the window.

type Chat = { screen: boolean; /** The user wrote in it, so somebody is there again. */ joined: boolean; /** Codex asks about each command until the work under way ends. */ asks: boolean; held: string[] };
const chats = new Map<string, Chat>();
let told = (_id: string) => {};
export const whenJoined = (f: (id: string) => void) => { told = f; };
export const beAlone = (id: string, screen: boolean) => { chats.delete(id); chats.set(id, { screen, joined: false, asks: true, held: [] }); };
/** Whether nobody is there in this chat. */
export const isAlone = (id: string) => chats.get(id)?.joined === false;
/** Whether its work under way began while nobody was there. */
export const beganAlone = (id: string) => !!chats.get(id)?.asks;
/** Whether it was started without the tools for the screen. */
export const handless = (id: string) => chats.get(id)?.screen === false;
/** The user is there. Each of their messages says so, as after a restart nothing is known here about a run of before. */
export const join = (id: string) => { const c = chats.get(id); if (c) c.joined = true; told(id); };
/** The run whose work began last while nobody was there. What a helper of it asks comes from a thread that nobody here knows. */
export const runner = () => { const [id, c] = [...chats].at(-1) ?? []; return c?.asks ? id! : ""; };
/** New work begins, and the user is there for it. */
export const atEase = (id: string) => { const c = chats.get(id); if (c?.joined) c.asks = false; };
/** It is a chat like any other. */
export const noMore = (id: string) => { chats.delete(id); };
export const holdUp = (id: string, what: string) => { const h = chats.get(id)?.held; if (h && !h.includes(what)) h.push(what); };
export const heldUp = (id: string) => chats.get(id)?.held ?? [];

const NAMES = new Set(("if else elseif foreach for while do until switch in param begin process end try catch finally return break continue exit throw default function "
  + "% ? foreach-object where-object where select-object select sort-object sort group-object group measure-object measure compare-object format-table ft format-list fl format-wide out-string out-null out-host out-file tee-object tee "
  + "write-output write-host write-warning write-verbose write-error write-progress echo convertto-json convertfrom-json convertto-csv convertfrom-csv convertto-html import-csv export-csv "
  + "set-location cd chdir sl push-location pushd pop-location popd join-path split-path resolve-path convert-path test-path select-string sls set-content add-content sc ac "
  + "new-item ni mkdir md move-item move mv mi copy-item copy cp cpi rename-item ren rni compress-archive expand-archive set-strictmode set-variable start-sleep sleep "
  + "ls dir gci gc cat type pwd gi gl gp tree findstr rg git").split(" "));
/** What PowerShell takes for something else than a function of that name, and programs. A function cannot make them harmless. */
const TAKEN = new Set(("ac asnp clc clear clhy cli clp cls clv cnsn compare copy cpp curl cvpa dbp del diff dnsn ebp epal epcsv epsn erase etsn exsn fc fhx gal gbp gcb gcim gcm gcs gdr ghy gjb gm gmo gpv gsn gsnp gsv gtz gu gv gwmi h history icim icm iex ihy ii "
  + "inmo ipal ipcsv ipmo ipsn irm ise iwmi iwr kill lp man mount nal ndr nmo npssc nsn nv ogv oh p popd ps r rbp rcjb rcsn rd rdr ri rjb rm rmdir rmo rsn rsnp rujb rv rvpa rwmi sajb sal saps sasv sbp scb si shcm sls sp spjb spps spsv start stz sujb sv swmi trcm wget wjb "
  + "cmd powershell pwsh python python3 pythonw py node npm npx deno bun bash sh wsl perl ruby php java dotnet cargo go gh ssh scp sftp ftp telnet nc nslookup ping net netsh sc reg schtasks shutdown format diskpart cipher robocopy xcopy move ren attrib icacls takeown taskkill wmic msiexec "
  + "rundll32 regsvr32 mshta cscript wscript certutil bitsadmin winget choco scoop pip pip3 uv ffmpeg 7z tar explorer notepad calc msg mail outlook").split(" "));
const FREE = (name: string) => !!name && !NAMES.has(name) && !TAKEN.has(name) && /^[a-z_][\w-]*$/.test(name) && !/^(remove|clear|invoke|send|start|stop|restart|set|install|uninstall|format|publish|enable|disable|register|unregister|reset|restore|update|debug)-/.test(name) && !/^new-(object|psdrive|service|psession|scheduledtask)/.test(name);
const GIT = new Set(["status", "log", "diff", "show", "add", "commit"]);
/** Types that only count, compare or take paths apart. */
const TYPE = /^\[(system\.)?(string|int|int32|int64|long|double|decimal|bool|array|char|regex|text\.regularexpressions\.regex|math|datetime|datetimeoffset|timespan|guid|void|convert|environment|ordered|hashtable|pscustomobject|psobject|switch|version|io\.path|io\.fileinfo|io\.directoryinfo|globalization\.cultureinfo|stringcomparison|consolecolor)(\[\])?\]/i;
/** What an object can be told to do that is more than a look. */
const DEED = /\.\s*(delete|send|upload|download|post|put|invoke|start(?!swith)|kill|exec|open|create|write)\w*\s*\(|\.foreach\s*\(\s*["']|SetEnvironmentVariable/i;

const level = (path: string) => path.replace(/^\\\\\?\\/, "").replace(/\//g, "\\").toLowerCase();
/** Whether a place lies in a folder. One without a drive is meant from there. */
export function inside(path: string, folder: string): boolean {
  const p = level(path), f = level(folder).replace(/\\+$/, "");
  if (/(^|\\)\.\.(\\|$)/.test(p) || !f) return false;
  return /^([a-z]:|\\)/.test(p) ? `${p.replace(/\\+$/, "")}\\`.startsWith(`${f}\\`) : true;
}
const WRITES = /(^|[\s;|&({=])(set-content|sc|add-content|ac|out-file|tee-object|tee|new-item|ni|mkdir|md|move-item|move|mv|mi|copy-item|copy|cp|cpi|rename-item|ren|rni|compress-archive|expand-archive|export-csv|git)(?=\s|$)|\.(moveto|copyto|save\w*|append\w*|encrypt|decrypt)\s*\(|(^|[^-=])>>?(?![&>])(?!\s*(\$null|nul)\b)/i;
/** Whether a command that writes names only places in the folder of the task. Windows and Codex keep it in there as well, but not
 * once the model asks for more rights, and Codex asks about that in the same words as about any other command. */
export function stays(command: string, cwd: string | undefined, folder: string | undefined): boolean {
  if (!WRITES.test(command)) return true;
  if (!cwd || !folder || !inside(cwd, folder)) return false;
  const f = level(folder).replace(/\\+$/, ""), home = f.match(/^[a-z]:\\users\\[^\\]+/)?.[0];
  let c = level(command);
  if (home) c = c.replace(/(^|[\s"'(=,])~(?=[\\\s"')]|$)/g, (_, b) => b + home).replace(/\$home\b|\$env:userprofile\b|\$\{env:userprofile\}/g, () => home);
  // Above it, from the root, the folders Windows names, and what is no disk.
  if (/(^|[\s"'(=,\\])\.\.(?=[\\\s"');|,}]|$)|(^|[\s"'(=,])\\(?=\w{2,})|(^|[\s"'(=,])~|\$home\b|\$\{?env:(?!computername|username)|(^|[^\w$])[a-z]{2,}:\\|getfolderpath|gettemppath|\.(parent|root)\b|psscriptroot|split-path(?![^;|\n]*-leaf)/.test(c)) return false;
  return [...c.matchAll(/(?<![a-z0-9_])[a-z]:/g)].every((m) => { const rest = c.slice(m.index); return rest.startsWith(f) && /^([\\\s"'`;,|)}]|$)/.test(rest.slice(f.length)); });
}

/** Whether a command of Windows PowerShell only looks at files, sorts them or writes them. Everything it does not know is not.
 * Without `copies` for undo, one that may write over a file is not either. */
export function harmless(command: string, copies = true): boolean {
  // Another PC, code hidden in letters, and what an object does by itself.
  if (/(^|[\s"'(=,])\\\\[\w.$?]/.test(command) || /<#|\u0000/.test(command) || DEED.test(command)) return false;
  // A method whose name is only known once it runs.
  if (/\.\s*(\$\w+|["']\w+["'])\s*\(/.test(command)) return false;
  const known = new Set(NAMES);
  type Word = { text: string; quoted: boolean };
  /** `by` is what ends it, `open` the brackets it stands in, where `@` is a table. */
  const parts: { words: Word[]; called: boolean; after: string; by: string; open: string[] }[] = [], open: string[] = [];
  let words: Word[] = [], word = "", quoted = false, called = false, after = "";
  const endWord = () => {
    const low = quoted ? "" : word.toLowerCase();
    // What stands behind these is a command of its own.
    const opens = !words.length && /^(return|throw|exit)$/.test(low), over = low === "in" && words.length === 1 && words[0].text.startsWith("$");
    if (over) words = [];
    if ((word || quoted) && !opens && !over) words.push({ text: word, quoted });
    word = ""; quoted = false;
  };
  const endPart = (by: string) => { endWord(); if (words.length) { parts.push({ words, called, after, by, open: [...open] }); called = false; } words = []; after = by; };
  const s = command.replace(/\r\n/g, "\n").replace(/`\n/g, " ").replace(/\d?>&\d/g, " ");
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    const here = c === "@" && /^@(["'])\n/.exec(s.slice(i, i + 3));
    if (here) {
      const end = s.indexOf(`\n${here[1]}@`, i + 2);
      if (end < 0 || (here[1] === '"' && s.slice(i, end).includes("$("))) return false;
      quoted = true; i = end + 2;
    } else if (c === "'" || c === '"') {
      const from = i + 1;
      for (i++; i < s.length; i++) {
        if (c === '"' && s[i] === "`") i++;
        else if (c === '"' && s[i] === "$" && s[i + 1] === "(") {
          // PowerShell carries out what stands in brackets inside a text.
          const begin = i + 2;
          let deep = 1;
          for (i = begin; i < s.length && deep; i++) deep += s[i] === "(" ? 1 : s[i] === ")" ? -1 : 0;
          if (deep || !harmless(s.slice(begin, --i), copies)) return false;
        } else if (s[i] === c) { if (s[i + 1] === c) i++; else break; }
      }
      // A quote that never ends.
      if (i >= s.length) return false;
      if (!word) quoted = true;
      word += s.slice(from, i);
    } else if (c === "#" && !word) { while (i + 1 < s.length && s[i + 1] !== "\n") i++; }
    else if (c === "`") return false;
    else if (/\s|,/.test(c)) { if (c === "\n") endPart(c); else endWord(); }
    else if (c === "&") { endPart(c); if (s[i + 1] === "&") i++; else called = true; }
    else if (";|(){}=".includes(c)) {
      const table = c === "{" && /@$/.test(word);
      endPart(c);
      if (c === "{") called = false;
      if (c === "{" || c === "(") open.push(table ? "@" : c); else if (c === "}" || c === ")") open.pop();
    }
    else word += c;
  }
  endPart("");
  return parts.every(({ words, called, after, by, open }) => {
    const rest = words.slice(1).map((w) => w.text.toLowerCase());
    // A type may also stand in the middle.
    if (words.some((w) => !w.quoted && w.text.includes("::") && !TYPE.test(w.text.replace(/^[-!+@]+/, "")))) return false;
    // Into a file that may be there already.
    if (!copies && words.some((w, n) => !w.quoted && /^\d?>(?!>)/.test(w.text) && !/^(\$null|nul)$/i.test(w.text.replace(/^\d?>/, "") || (words[n + 1]?.text ?? "")))) return false;
    let first = words[0].text;
    if (called) { if (!NAMES.has(first.toLowerCase())) return false; }
    else if (words[0].quoted) return true;
    first = first.replace(/^[!@+]+/, "").toLowerCase();
    if (!first || first.startsWith("$") || /^-[a-z]*$/.test(first) || /^-?\d+(\.\.?\d+)?(kb|mb|gb)?$/.test(first) || (/^\.[a-z]\w*$/.test(first) && ")}".includes(after || "x")) || /^\[?\]/.test(first)) return true;
    if (first.startsWith("[")) return TYPE.test(first);
    if (/^\d?>/.test(first)) return true;
    // The names in a table.
    if (words.length === 1 && /^[a-z_]\w*$/.test(first) && by === "=" && open.at(-1) === "@") return true;
    // Known from here on, and only if it is made in any case.
    if (first === "function") { if (!FREE(rest[0] ?? "")) return false; if (!open.length) known.add(rest[0]); return true; }
    if (/^(get|convertto|convertfrom)-\w+$/.test(first)) return true;
    if (!known.has(first)) return false;
    if (first === "git") return GIT.has(rest[0] ?? "");
    if (first === "rg") return !rest.some((w) => w.startsWith("--pre") || w.startsWith("--hostname"));
    // "ForEach-Object Delete" tells each file to delete itself.
    if (first === "%" || first === "foreach-object") return rest.every((w) => /^-(begin|process|end)$/.test(w));
    if (!copies && !rest.some((w) => /^-(append|noclobber)$/.test(w)) && /^(set-content|sc|out-file|tee-object|tee|copy-item|copy|cp|cpi|export-csv)$/.test(first)) return false;
    // With -Force it takes the place of what is there. A folder that exists stays as it is.
    if (/^(move|copy|rename|new|compress|expand)-|^(ni|move|mv|mi|copy|cp|cpi|ren|rni)$/.test(first)) return !rest.some((w) => /^-(f|fo|for|forc|force|update)(:|$)/.test(w)) || (/^(new-item|ni)$/.test(first) && rest.includes("directory"));
    return true;
  });
}
