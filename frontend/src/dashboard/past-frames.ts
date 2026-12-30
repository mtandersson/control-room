/** Earlier hours for the time slider. A drag passes many hours, so requests are
 * not restarted on every step: one runs at a time, the last loaded hour stays
 * on the map meanwhile, and hours seen or next to the shown one are kept. */
export type Frame = { progress: { read: number; total: number } };
export type Wanted = { at: number; zone: string };
const HOUR = 3_600_000, KEPT = 200, NEAR = [-1, 1, -2, 2];

export function pastFrames<T extends Frame>(
  read: (wanted: Wanted, signal: AbortSignal) => Promise<T>,
  show: (frame: T|null, failed: boolean) => void,
  latest: () => number,
  refresh = { filling: 5_000, settled: 60_000 },
) {
  const kept = new Map<string, T>();
  const key = (w: Wanted) => `${w.at} ${w.zone}`;
  let wanted: Wanted|null = null, asked: Wanted|null = null, step = 0, shown = 0, busy = false;
  let timer: ReturnType<typeof setTimeout>|undefined, request = new AbortController();
  function keep(w: Wanted, frame: T) {
    // A half-read hour is still being filled in, so it is read again.
    if (frame.progress.read < frame.progress.total) return;
    kept.delete(key(w)); kept.set(key(w), frame);
    if (kept.size > KEPT) kept.delete(kept.keys().next().value!);
  }
  async function run() {
    if (busy) return;
    busy = true;
    const signal = request.signal;
    while (!signal.aborted && asked) {
      const w = asked, at = step; asked = null;
      let filled = false;
      try {
        const frame = await read(w, signal);
        if (signal.aborted) break;
        keep(w, frame);
        filled = frame.progress.read >= frame.progress.total;
        // A kept hour chosen after this request started stays on the map.
        if (at >= shown) { shown = at; show(frame, false); }
        if (!asked) {
          clearTimeout(timer);
          timer = setTimeout(() => { asked = wanted; void run(); }, frame.progress.read < frame.progress.total ? refresh.filling : refresh.settled);
        }
      } catch {
        if (signal.aborted) break;
        if (!asked) { if (!kept.has(key(w))) show(null, true); clearTimeout(timer); timer = setTimeout(() => { asked = wanted; void run(); }, refresh.settled); }
        continue;
      }
      // Neighbours of a half-read hour would not be kept.
      if (filled) for (const hours of NEAR) {
        if (asked || signal.aborted) break;
        const next = { at: w.at + hours * HOUR, zone: w.zone };
        if (next.at >= latest() || kept.has(key(next))) continue;
        try { keep(next, await read(next, signal)); } catch { break; }
      }
    }
    if (signal === request.signal) busy = false;
  }
  return {
    want(next: Wanted) {
      wanted = asked = next; step++; clearTimeout(timer);
      const hit = kept.get(key(next));
      if (hit) { shown = step; show(hit, false); }
      void run();
    },
    stop() {
      clearTimeout(timer); request.abort(); request = new AbortController();
      wanted = asked = null; busy = false;
    },
  };
}
