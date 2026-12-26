// Keeps what goes between this phone and the PC from everyone else on the network. src-tauri/src/sealed.rs is the other side
// and says how it works. Browsers keep their own encryption for https pages, so it comes from the noble libraries.
import { chacha20poly1305 } from "@noble/ciphers/chacha.js";
import { x25519 } from "@noble/curves/ed25519.js";
import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex, concatBytes, hexToBytes, utf8ToBytes } from "@noble/hashes/utils.js";

export type Line = { id: string; up: Uint8Array; down: Uint8Array; n: number };
export type Answer = { ok: boolean; status: number; json: () => Promise<any> };

const nonce = (n: number) => { const b = new Uint8Array(12); new DataView(b.buffer).setBigUint64(4, BigInt(n)); return b; };
const about = (id: string, n: number) => utf8ToBytes(`${id} ${n}`);

export function agree(secret: Uint8Array, id: string, pc: Uint8Array): Line {
  const shared = x25519.getSharedSecret(secret, pc), open = x25519.getPublicKey(secret);
  const key = (way: string) => sha256(concatBytes(utf8ToBytes(`tephra 1 ${way}`), shared, open, pc));
  return { id, up: key("up"), down: key("down"), n: 0 };
}
export const seal = (l: Line, n: number, words: Uint8Array) => chacha20poly1305(l.up, nonce(n), about(l.id, n)).encrypt(words);
export const unseal = (l: Line, n: number, sealed: Uint8Array) => chacha20poly1305(l.down, nonce(n), about(l.id, n)).decrypt(sealed);

/** A head in JSON, its length before it, and then any bytes. */
export function pack(head: object, body: Uint8Array) {
  const h = utf8ToBytes(JSON.stringify(head)), size = new Uint8Array(4);
  new DataView(size.buffer).setUint32(0, h.length);
  return concatBytes(size, h, body);
}
export function unpack(all: Uint8Array): [any, Uint8Array] {
  const size = new DataView(all.buffer, all.byteOffset).getUint32(0);
  return [JSON.parse(new TextDecoder().decode(all.subarray(4, 4 + size))), all.subarray(4 + size)];
}

const post = (path: string, body: BodyInit, more: Record<string, string> = {}) => fetch(path, { cache: "no-store", method: "POST", body, headers: { "X-Tephra": "1", ...more } });
const failed = (status: number): Answer => ({ ok: false, status, json: async () => ({}) });

let line: Promise<Line> | null = null;
async function open(key: string): Promise<Line> {
  const secret = x25519.utils.randomSecretKey();
  const r = await post("/hello", bytesToHex(x25519.getPublicKey(secret)));
  if (!r.ok) throw new Error(`hello ${r.status}`);
  const { id, open } = await r.json();
  const l = agree(secret, id, hexToBytes(open));
  // Says which device this is. Until then the PC takes nothing long.
  await through(l, key, "GET", "/me");
  return l;
}

/** One request and its answer. Null if the PC does not know the line any more, for example after Tephra was started again. */
async function through(l: Line, key: string, method: string, path: string, body: Uint8Array = new Uint8Array(), language = ""): Promise<Answer | null> {
  const n = ++l.n;
  const r = await post("/sealed", seal(l, n, pack({ method, path, key, language }, body)) as Uint8Array<ArrayBuffer>, { Line: l.id, Number: String(n) });
  if (r.status === 409) return null;
  if (!r.ok) return failed(r.status);
  const [head, words] = unpack(unseal(l, n, new Uint8Array(await r.arrayBuffer())));
  return { ok: head.status >= 200 && head.status < 300, status: head.status, json: async () => JSON.parse(new TextDecoder().decode(words)) };
}

export async function sealed(key: string, method: string, path: string, body?: Uint8Array, language?: string): Promise<Answer> {
  // The PC refuses what it cannot open without doing any of it, so asking again on a new line is safe.
  for (let turn = 0; turn < 2; turn++) {
    const mine = (line ??= open(key));
    let l: Line;
    try { l = await mine; } catch (e) { if (line === mine) line = null; throw e; }
    const answer = await through(l, key, method, path, body, language);
    if (answer) return answer;
    if (line === mine) line = null;
  }
  return failed(409);
}
