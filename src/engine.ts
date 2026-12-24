// JSON-RPC over the Codex app-server. Nothing outside this file and store.ts knows the protocol.
import { Channel, invoke } from "@tauri-apps/api/core";

type Handler = (method: string, params: any, id?: number | string) => void;

type Waiting = { resolve: (v: any) => void; reject: (e: Error) => void };

export class Engine {
  private nextId = 1;
  private generation = 0;
  private waiting = new Map<number | string, Waiting>();
  constructor(private name: string) {}

  private send = (message: object) => invoke("engine_send", { name: this.name, message: JSON.stringify(message) });
  private drop(why: string) {
    for (const w of this.waiting.values()) w.reject(new Error(why));
    this.waiting.clear();
  }

  request = <T = any>(method: string, params: object = {}): Promise<T> => {
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.send({ id, method, params }).catch((e) => {
        this.waiting.delete(id);
        reject(new Error(String(e)));
      });
    });
  };
  reply = (id: number | string, result: object) => this.send({ id, result });
  refuse = (id: number | string, message: string) => this.send({ id, error: { code: -32601, message } });

  /** Starts the Codex in use, or one downloaded version of it. */
  start = async (models: object, model: string, onEvent: Handler, version: string | null = null, compact: number | null = null, computer = false) => {
    const mine = ++this.generation;
    this.drop("Codex restarted");
    const events = new Channel<string>();
    events.onmessage = (line) => {
      if (mine !== this.generation) return; // a replaced engine's last words
      let m: any;
      try {
        m = JSON.parse(line);
      } catch {
        return;
      }
      if (m.method) {
        if (m.method === "tephra/engineStopped") this.drop("Codex stopped");
        return onEvent(m.method, m.params, m.id);
      }
      const w = this.waiting.get(m.id);
      this.waiting.delete(m.id);
      if (m.error) w?.reject(new Error(m.error.message));
      else w?.resolve(m.result);
    };
    await invoke("engine_start", { name: this.name, version, models, model, compact, computer, events });
    await this.request("initialize", {
      clientInfo: { name: "tephra", title: "Tephra", version: "1.2.2" },
      capabilities: { experimentalApi: true, requestAttestation: false },
    });
    await this.send({ method: "initialized" });
  };
}

export const { request, reply, refuse, start } = new Engine("main");
