// Formatted text. Each paragraph or code block is its own element, so finished ones are never redrawn while text streams in.
import DOMPurify from "dompurify";
import { Marked } from "marked";
import { createMemo, Index } from "solid-js";
import { escape, paint } from "./code";

const STREAMING = 8_000;
const marked = new Marked({
  renderer: {
    code({ text, lang, raw }) {
      const language = lang?.match(/^[\w+#.-]+/)?.[0] ?? "";
      // A long block still being written is colored once it closes, which keeps every frame quick.
      const open = /^\s*(`{3}|~{3})/.test(raw) && !/\n\s*(`{3,}|~{3,})\s*$/.test(raw);
      const body = open && text.length > STREAMING ? escape(text) : paint(text, language.toLowerCase());
      return `<div class="code"><div class="head"><span>${escape(language || "text")}</span><button class="copy">Copy</button></div><pre><code>${body}</code></pre></div>`;
    },
  },
});

export function Markdown(p: { text: string }) {
  let done = new Map<string, string>();
  const blocks = createMemo(() => {
    const now = new Map<string, string>();
    const html = marked.lexer(p.text ?? "").filter((t) => t.type !== "space" && t.type !== "def").map((t) => {
      const made = done.get(t.raw) ?? DOMPurify.sanitize(marked.parser([t]));
      now.set(t.raw, made);
      return made;
    });
    done = now;
    return html;
  });
  return <div class="md"><Index each={blocks()}>{(html) => <div innerHTML={html()} />}</Index></div>;
}
