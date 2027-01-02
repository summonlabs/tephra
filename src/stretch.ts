// Lets speech go faster without raising its pitch: short pieces are laid over each other where they fit best (WSOLA). At the usual pace what
// comes out is what went in, so the pace can change in the middle of a word. No imports, so tests/stretch.mjs can run it.

/** 15 ms at 24,000 samples a second, and how far around the right place a better fit is looked for. */
const HOP = 360, SEEK = 160;

export function stretcher() {
  let buf = new Float32Array(0), last = -HOP, want = 0;
  return {
    /** Takes sound, and gives back what can be played of all so far. */
    take(more: Float32Array, rate: number): Float32Array {
      const all = new Float32Array(buf.length + more.length);
      all.set(buf); all.set(more, buf.length);
      buf = all;
      const out: Float32Array[] = [];
      // The piece that would follow by itself is `next`. Another one a little further on takes over from it.
      for (let next = last + HOP; Math.max(next, want + SEEK) + HOP <= buf.length; next = last + HOP) {
        let at = next;
        if (rate !== 1) {
          let best = -Infinity;
          for (let q = Math.max(0, Math.round(want) - SEEK); q <= want + SEEK; q += 2) {
            let fit = 0, loud = 1e-9;
            for (let i = 0; i < HOP; i += 2) { fit += buf[q + i] * buf[next + i]; loud += buf[q + i] * buf[q + i]; }
            fit /= Math.sqrt(loud);
            if (fit > best) { best = fit; at = q; }
          }
        } else want = next;
        const piece = new Float32Array(HOP);
        for (let i = 0; i < HOP; i++) piece[i] = buf[next + i] + (buf[at + i] - buf[next + i]) * (i / HOP);
        out.push(piece);
        last = at;
        want += HOP * rate;
      }
      const gone = Math.max(0, Math.min(last, Math.floor(want) - SEEK));
      buf = buf.slice(gone); last -= gone; want -= gone;
      const whole = new Float32Array(out.length * HOP);
      out.forEach((p, i) => whole.set(p, i * HOP));
      return whole;
    },
    /** What is left at the end. */
    rest(): Float32Array { const r = buf.slice(Math.max(0, last + HOP)); buf = new Float32Array(0); last = -HOP; want = 0; return r; },
  };
}
