// The test every new Codex must pass before Tephra uses it: one small real task, touching each message Tephra relies on.
import { invoke } from "@tauri-apps/api/core";
import { Engine } from "./engine";

const LIMIT = 240_000;
const need = (ok: unknown, what: string) => { if (!ok) throw new Error(what); };

/** Throws with a plain reason if this Codex cannot do Tephra's work. Null tests the one in use. */
export async function trial(version: string | null, models: object, model: string, effort: string) {
  const engine = new Engine("trial");
  const cwd = await invoke<string>("trial_open");
  const seen = new Set<string>();
  let tokens = false, changes: any[] = [], reply = "", timer = 0;
  try {
    await Promise.race([
      new Promise((_, fail) => { timer = window.setTimeout(() => fail(new Error("the test task took too long")), LIMIT); }),
      (async () => {
        let done!: (turn: any) => void, fail!: (e: Error) => void;
        const finished = new Promise<any>((a, b) => { done = a; fail = b; });
        finished.catch(() => {});
        await engine.start(models, model, (method, p, id) => {
          if (id !== undefined) return void engine.refuse(id, "not in a test");
          seen.add(method);
          if (method === "tephra/engineStopped") fail(new Error("Codex stopped during the test"));
          if (method === "thread/tokenUsage/updated") tokens = p.tokenUsage?.last?.totalTokens > 0;
          if (method === "item/completed" && p.item?.type === "fileChange") changes.push(...(p.item.changes ?? [undefined]));
          if (method === "item/completed" && p.item?.type === "agentMessage") reply = p.item.text;
          if (method === "turn/completed") done(p.turn);
        }, version);
        const { thread } = await engine.request("thread/start", { cwd, model, sandbox: "workspace-write", approvalPolicy: "never" });
        need(thread?.id, "it did not open a session");
        await engine.request("turn/start", {
          threadId: thread.id, model, effort: effort || null, approvalPolicy: "never",
          sandboxPolicy: { type: "workspaceWrite", writableRoots: [], networkAccess: false, excludeTmpdirEnvVar: false, excludeSlashTmp: false },
          input: [{ type: "text", text: "Edit rock.txt so that it contains only the word tephra. Then say done.", text_elements: [] }],
        });
        const turn = await finished;
        need(turn?.status === "completed", turn?.error?.message ?? "it did not finish the test task");
        for (const event of ["turn/started", "item/started", "item/completed", "item/agentMessage/delta"]) need(seen.has(event), `it never sent ${event}`);
        need(reply, "its answer was empty");
        need(tokens, "it did not report its context use");
        need(changes.every((c) => c?.path && c.kind?.type && typeof c.diff === "string"), "its file changes look different");
        await engine.request("thread/name/set", { threadId: thread.id, name: "Test" });
        const { data } = await engine.request("thread/list", { limit: 200, sortKey: "updated_at", sourceKinds: ["appServer", "vscode", "cli"] });
        need(data?.some((t: any) => t.id === thread.id && t.cwd && t.updatedAt), "it lost the session");
        const again = await engine.request("thread/resume", { threadId: thread.id, model, modelProvider: "basalt", approvalPolicy: "never" });
        need(again.thread?.turns?.[0]?.items?.some((i: any) => i.type === "userMessage" && i.content?.[0]?.text), "it could not reopen the session");
        const found = await engine.request("fuzzyFileSearch", { query: "rock", roots: [cwd], cancellationToken: "test" });
        need(found.files?.some((f: any) => /rock\.txt$/.test(f.path)), "its file search found nothing");
        await engine.request("thread/delete", { threadId: thread.id });
      })(),
    ]);
  } finally {
    clearTimeout(timer);
    const made = await invoke<string>("trial_close");
    if (reply) need(made === "tephra", "it did not make the change it was asked for");
  }
}
