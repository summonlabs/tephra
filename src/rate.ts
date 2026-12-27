/** Tracks smooth recent download speed in bytes/sec over a ~2.5s rolling window. */
export function rateTracker() {
  const pts: [number, number][] = [];
  return (done: number): number => {
    const now = Date.now();
    pts.push([now, done]);
    while (pts.length > 2 && now - pts[1][0] > 2500) pts.shift();
    const dt = (now - pts[0][0]) / 1000;
    const db = done - pts[0][1];
    return dt >= 0.2 && db > 0 ? db / dt : 0;
  };
}

/** Formats bytes/sec cleanly as KB/s, MB/s, or GB/s (empty string when below 1 KB/s). */
export function fmtRate(bps: number): string {
  if (!bps || bps < 1024) return "";
  if (bps >= 1e9) return `${(bps / 1e9).toFixed(2)} GB/s`;
  if (bps >= 1e6) return `${(bps / 1e6).toFixed(bps >= 1e8 ? 0 : 1)} MB/s`;
  return `${Math.round(bps / 1e3)} KB/s`;
}
