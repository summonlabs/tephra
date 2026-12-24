// How long a number to link with is still good, counting down.
import { createSignal, onCleanup } from "solid-js";

export function Left(p: { until: number }) {
  const [now, setNow] = createSignal(Date.now());
  const clock = setInterval(() => setNow(Date.now()), 250);
  onCleanup(() => clearInterval(clock));
  const left = () => Math.max(0, Math.ceil((p.until - now()) / 1000));
  return (
    <div class="left" classList={{ soon: left() <= 20 }}>
      <div class="track" aria-hidden="true"><div style={{ width: `${Math.min(100, ((p.until - now()) / 120_000) * 100)}%` }} /></div>
      <span role="timer">{`${Math.floor(left() / 60)}:${String(left() % 60).padStart(2, "0")}`}</span>
    </div>
  );
}
