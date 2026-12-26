// Moves a row of a list, or a whole folder, with the mouse or, after a long press, with a finger. The row follows it and the others make room.

/** Starts with a press on a row. `rows` are the elements in their order; `done` gets where the row was and where it went. */
export function drag(e: PointerEvent, row: HTMLElement, rows: HTMLElement[], done: (from: number, to: number) => void) {
  const from = rows.indexOf(row);
  if (e.button !== 0 || from < 0 || rows.length < 2 || (e.target as Element).closest("input, .tools, .sure")) return;
  const finger = e.pointerType !== "mouse", list = row.closest<HTMLElement>("nav, .files")!;
  const startX = e.clientX, startY = e.clientY, startScroll = list.scrollTop;
  let on = false, over = false, y = startY, to = from, frame = 0;
  let tops: number[] = [], highs: number[] = [], room = 0;

  const begin = () => {
    on = true;
    tops = rows.map((r) => r.getBoundingClientRect().top); highs = rows.map((r) => r.offsetHeight);
    // Folders stand a little apart, so what makes room moves by that as well.
    room = highs[from] + Math.max(0, tops[1] - tops[0] - highs[0]);
    for (const r of rows) r.classList.add(r === row ? "held" : "aside");
    document.body.classList.add("dragging");
    frame = requestAnimationFrame(turn);
  };
  const place = () => {
    const last = rows.length - 1;
    // It stays among its own.
    const by = Math.max(tops[0] - tops[from], Math.min(tops[last] + highs[last] - highs[from] - tops[from], y - startY + list.scrollTop - startScroll));
    // A row gives way once the held one covers half of it.
    const top = tops[from] + by, low = top + highs[from], middle = (n: number) => tops[n] + highs[n] / 2;
    to = from;
    while (to < last && low > middle(to + 1)) to++;
    if (to === from) while (to > 0 && top < middle(to - 1)) to--;
    row.style.translate = `0 ${by}px`;
    rows.forEach((r, n) => { if (n !== from) r.style.translate = n > from && n <= to ? `0 ${-room}px` : n < from && n >= to ? `0 ${room}px` : ""; });
  };
  /** A long list scrolls along when the row is held at its edge. */
  const turn = () => {
    const box = list.getBoundingClientRect(), near = 28;
    const pull = y < box.top + near ? y - box.top - near : y > box.bottom - near ? y - box.bottom + near : 0;
    if (pull) list.scrollTop += Math.max(-12, Math.min(12, pull / 3));
    place();
    frame = requestAnimationFrame(turn);
  };
  const move = (m: PointerEvent) => {
    if (m.pointerId !== e.pointerId) return;
    y = m.clientY;
    if (on) return;
    const far = Math.hypot(m.clientX - startX, y - startY);
    // A finger that moves at once scrolls the list.
    if (finger ? far > 10 : far > 4) { if (finger) end(false); else begin(); }
  };
  const hold = finger ? setTimeout(begin, 350) : 0;
  const still = (t: Event) => { if (on && t.cancelable) t.preventDefault(); };
  const key = (k: KeyboardEvent) => { if (on && k.key === "Escape") { k.stopPropagation(); end(false); } };
  const up = (u: PointerEvent) => { if (u.pointerId === e.pointerId) end(u.type === "pointerup"); };
  /** The press that moved a row must not open its chat as well. */
  const click = (c: MouseEvent) => { c.preventDefault(); c.stopPropagation(); };

  function end(keep: boolean) {
    if (over) return;
    over = true;
    clearTimeout(hold); cancelAnimationFrame(frame);
    document.removeEventListener("pointermove", move); document.removeEventListener("pointerup", up); document.removeEventListener("pointercancel", up);
    document.removeEventListener("touchmove", still); document.removeEventListener("contextmenu", still); document.removeEventListener("keydown", key, true);
    if (!on) return;
    document.addEventListener("click", click, true);
    setTimeout(() => document.removeEventListener("click", click, true), 60);
    if (keep) place(); else { to = from; for (const r of rows) if (r !== row) r.style.translate = ""; }
    // The row glides into its place, and only then does the list change, so nothing jumps.
    row.classList.add("aside");
    row.style.translate = to === from ? "" : `0 ${to > from ? tops[to] + highs[to] - highs[from] - tops[from] : tops[to] - tops[from]}px`;
    setTimeout(() => {
      for (const r of rows) { r.classList.remove("held", "aside"); r.style.translate = ""; }
      document.body.classList.remove("dragging");
      if (to !== from) done(from, to);
    }, 130);
  }
  document.addEventListener("pointermove", move); document.addEventListener("pointerup", up); document.addEventListener("pointercancel", up);
  document.addEventListener("touchmove", still, { passive: false }); document.addEventListener("contextmenu", still); document.addEventListener("keydown", key, true);
}
