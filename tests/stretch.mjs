import test from "node:test";
import assert from "node:assert/strict";
import { stretcher } from "../src/stretch.ts";

const R = 24000, tone = (hz, s) => Float32Array.from({ length: R * s }, (_, i) => 0.4 * Math.sin((2 * Math.PI * hz * i) / R) + 0.2 * Math.sin((4 * Math.PI * hz * i) / R));
function through(sound, rate) {
  const s = stretcher(), out = [];
  for (let i = 0; i < sound.length; i += 1920) out.push(...s.take(sound.subarray(i, i + 1920), typeof rate === "function" ? rate(i / sound.length) : rate));
  return Float32Array.from([...out, ...s.rest()]);
}
const pitch = (x) => { let n = 0; for (let i = 1; i < x.length; i++) if (x[i - 1] < 0 && x[i] >= 0) n++; return (n * R) / x.length; };
const jump = (x) => x.reduce((m, v, i) => (i ? Math.max(m, Math.abs(v - x[i - 1])) : 0), 0);

test("at the usual pace nothing is changed", () => { const a = tone(190, 2); assert.deepEqual(through(a, 1), a); });
test("faster is shorter, at the same pitch and without a click", () => {
  for (const hz of [110, 190, 240]) {
    const a = tone(hz, 3), b = through(a, 1.25);
    assert.ok(Math.abs(b.length / a.length - 0.8) < 0.02, `${hz}: ${b.length / a.length}`);
    assert.ok(Math.abs(pitch(b) / pitch(a) - 1) < 0.02, `${hz}: ${pitch(a)} ${pitch(b)}`);
    assert.ok(jump(b) < jump(a) * 1.5, `${hz}: ${jump(a)} ${jump(b)}`);
  }
});
test("the pace may change on the way, and nothing is lost at the end", () => {
  const a = tone(170, 3), b = through(a, (at) => (at > 0.3 && at < 0.7 ? 1.25 : 1));
  assert.ok(b.length < a.length * 0.95 && b.length > a.length * 0.88, String(b.length / a.length));
  assert.ok(jump(b) < jump(a) * 1.5 && Math.abs(pitch(b) / pitch(a) - 1) < 0.02);
  assert.deepEqual(b.slice(-200), a.slice(-200));
});
