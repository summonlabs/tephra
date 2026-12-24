// A stand-in for Basalt with scripted answers, so the window can be tested without a model. The words of the last
// message decide what the "model" does.
import http from "node:http";

export const b = {
  up: true, model: "stand-in-30b", context: 131072, images: true, efforts: ["low", "high"], refuse: 0,
  asked: [], slot: null, done: [], checks: 0,
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const texts = (i) => (i.content ?? []).map((c) => c.text ?? "").join("\n");
const said = (i) => i.type === "message" && i.role === "user" && !texts(i).startsWith("<environment_context>");
const run = (cmd, more = "") => `const r = await tools.exec_command({cmd: ${JSON.stringify(cmd)}, yield_time_ms: 20000${more}}); text(r.output);`;

export const MARKDOWN = "# Title\n\nSome **bold** text and `code`.\n\n- one\n- two\n\n```js\nconst lava = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<img src=x onerror=\"window.hacked=1\">";

function script(q) {
  const all = JSON.stringify(q.input);
  if (!q.tools?.length || all.includes("CONTEXT CHECKPOINT")) return { text: "SUMMARY: the work so far.", tokens: 900, pace: 120 };
  const last = q.input.findLastIndex(said), words = last < 0 ? "" : texts(q.input[last]);
  const steps = q.input.slice(last + 1).filter((i) => i.type.endsWith("_call_output")).length;
  if (all.includes("You are checking another agent's")) {
    b.checks++;
    const missing = /twice/.test(words) && b.checks === 1 ? ["The second half is missing."] : [];
    return { text: JSON.stringify({ complete: !missing.length, missing, checked: "Read the files." }) };
  }
  const m = words.match(/^(\w+): ?([\s\S]*)/), [, kind, rest] = m ?? [];
  if (words.startsWith("Tephra's checker found")) return steps ? { text: "Fixed the second half." } : { tool: patch("second.txt", "two") };
  if (kind === "play") return steps ? { text: /ask/.test(rest) ? "Which slot may I use?" : "End of July." } : { tool: run("Write-Output played") };
  if (kind === "run") return steps ? { text: "Ran it." } : { think: "I should run this.", text: "Running it now.", tool: run(rest) };
  if (kind === "ask") return steps ? { text: "Done asking." } : { tool: run(rest, `, sandbox_permissions: "require_escalated", justification: "May I run this?"`) };
  if (kind === "write") return steps ? { text: `Wrote ${rest}.` } : { think: "A file is needed.\nIt holds two lines.\nThen I am done.", tool: patch(rest.split(" ")[0], "const one = 1;\nconst two = 2;") };
  if (kind === "slow") return { text: Array.from({ length: +rest || 60 }, (_, i) => `word${i}`).join(" "), pace: 60 };
  if (kind === "steps") return steps < +rest ? { tool: run(`Write-Output step${steps}; Start-Sleep -Milliseconds 700`) } : { text: "All steps done." };
  if (kind === "bad") return { status: 400, error: { message: rest || "request is broken", type: "invalid_request_error" } };
  if (kind === "prefill") return { read: 2500, text: "Read it all." };
  if (/markdown/.test(words)) return { text: MARKDOWN };
  return { think: "Short thought here.", text: `You said: ${words.slice(0, 60)}` };
}
const patch = (file, body) => `const r = await tools.apply_patch(${JSON.stringify(`*** Begin Patch\n*** Add File: ${file}\n${body.split("\n").map((l) => `+${l}`).join("\n")}\n*** End Patch`)}); text(r);`;

let n = 0;
async function respond(q, res) {
  const made = JSON.stringify(q.input).length, tokens = Math.round(made / 4);
  b.asked.push(q);
  const json = (status, body) => { res.writeHead(status, { "content-type": "application/json" }); res.end(JSON.stringify(body)); };
  if (tokens > b.context || (b.refuse && tokens > b.refuse)) {
    const room = b.refuse || b.context;
    return json(400, { error: { message: `request exceeds the context window: prompt (${tokens} tokens) leaves no room to answer in the context (${room}); requests are never truncated`, type: "invalid_request_error", param: "input", code: "context_length_exceeded" } });
  }
  const s = script(q), id = `r_${++n}`, began = Date.now();
  if (s.error) return json(s.status, { error: s.error });
  res.writeHead(200, { "content-type": "text/event-stream" });
  let gone = false;
  res.on("close", () => (gone = true));
  const send = (type, d) => !gone && res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...d })}\n\n`);
  send("response.created", { response: { id, status: "in_progress", output: [] } });
  b.slot = { state: "prefill", prompt_tokens: tokens, prefill_done: null, started: began };
  if (s.read) for (let i = 0; i <= 10 && !gone; i++) { b.slot.prefill_done = Math.round((tokens * i) / 10); await sleep(s.read / 10); }
  b.slot = { state: "decoding", prompt_tokens: tokens, prefill_done: tokens, started: began };
  const output = [];
  const item = async (body, field, delta, text) => {
    const at = output.length;
    send("response.output_item.added", { output_index: at, item: { ...body, status: "in_progress" } });
    for (const part of s.pace ? text.split(/(?<= )/) : [text]) {
      if (gone) return;
      send(delta, { item_id: body.id, output_index: at, content_index: 0, delta: part });
      if (s.pace) await sleep(s.pace);
    }
    const whole = { ...body, status: "completed", ...field(text) };
    output.push(whole);
    send("response.output_item.done", { output_index: at, item: whole });
  };
  if (s.think) await item({ id: `rs_${n}`, type: "reasoning", summary: [], content: [] }, (t) => ({ content: [{ type: "reasoning_text", text: t }] }), "response.reasoning_text.delta", s.think);
  if (s.text) await item({ id: `msg_${n}`, type: "message", role: "assistant", content: [] }, (t) => ({ content: [{ type: "output_text", text: t, annotations: [] }] }), "response.output_text.delta", s.text);
  if (s.tool) await item({ id: `ctc_${n}`, type: "custom_tool_call", call_id: `call_${n}`, name: "exec", input: "" }, (t) => ({ input: t }), "response.custom_tool_call_input.delta", s.tool);
  const written = Math.round(((s.think ?? "") + (s.text ?? "") + (s.tool ?? "")).length / 4), reused = Math.round(tokens * 0.8);
  send("response.completed", { response: { id, status: "completed", output, usage: { input_tokens: s.tokens ?? tokens, input_tokens_details: { cached_tokens: reused }, output_tokens: written, output_tokens_details: { reasoning_tokens: 0 }, total_tokens: tokens + written } } });
  b.slot = null;
  b.done.unshift({ id, time: Date.now() / 1000, duration_s: (Date.now() - began) / 1000, finish: gone ? "cancelled" : "stop", prompt_tokens: tokens, reused, output_tokens: written, prompt_ms: 100, decode_tok_s: 123, ttft_s: 0.1, drafts_offered: 10, drafts_accepted: 5 });
  res.end();
}

export const server = http.createServer((q, res) => {
  if (!b.up) return q.socket.destroy();
  let body = "";
  q.on("data", (d) => (body += d));
  q.on("end", () => {
    const json = (o) => { res.writeHead(200, { "content-type": "application/json" }); res.end(JSON.stringify(o)); };
    if (q.url.endsWith("/responses")) return respond(JSON.parse(body), res);
    if (q.url.endsWith("/models")) return json({ object: "list", data: [{ id: b.model, object: "model", status: { value: b.model ? "loaded" : "loading" }, context_length: b.context, architecture: { input_modalities: b.images ? ["text", "image"] : ["text"] }, reasoning: { supported_efforts: b.efforts, default_effort: "high" } }] });
    if (q.url === "/slots") return json([{ id: 0, state: "idle", prompt_tokens: 0, prefill_done: 0, ...b.slot }]);
    json({ live: { state: b.slot?.state ?? "idle", tok_s: b.slot?.state === "decoding" ? 123 : null }, requests: b.done.slice(0, 20), hardware: { gpus: [{ mem_used: 8 * 2 ** 30, mem_total: 32 * 2 ** 30, temp: 40, power: 90 }] }, totals: {} });
  });
});
