/** Asks the server again when it has, or expects, something new. */

/** Used when the server cannot say, such as while it restarts. */
export const FALLBACK_MS = 60_000;
const SHORTEST = 1_000, LONGEST = 15 * 60_000;
// A timer stands still while the computer sleeps, so the clock is looked at
// this often. That contacts nobody.
const LOOK_MS = 5_000;

export type Clocks = { wall: () => number; steady: () => number };
const CLOCKS: Clocks = { wall: () => Date.now(), steady: () => performance.now() };

/** The wait to use for what an answer said, in milliseconds. */
export const waitOf = (said: unknown) => typeof said === 'number' && Number.isFinite(said)
  ? Math.min(LONGEST, Math.max(SHORTEST, said)) : FALLBACK_MS;

/** Calls `run` once, `wait` ms from now. Returns what cancels it. The time has
 * come when either clock says so: the steady one may stand still in sleep, and
 * the one on the wall can be set back. */
export function after(wait: number, run: () => void, clocks = CLOCKS) {
  const wall = clocks.wall() + wait, steady = clocks.steady() + wait;
  let timer: ReturnType<typeof setTimeout>;
  const left = () => Math.min(wall - clocks.wall(), steady - clocks.steady());
  function look() {
    clearTimeout(timer);
    const rest = left();
    if (rest > 0) { timer = setTimeout(look, Math.min(LOOK_MS, Math.ceil(rest))); return; }
    cancel(); run();
  }
  // Timers are slowed down in a hidden tab.
  const page = globalThis.document;
  function cancel() { clearTimeout(timer); page?.removeEventListener('visibilitychange', look); }
  page?.addEventListener('visibilitychange', look);
  look();
  return cancel;
}

/** Reads at once and then each time the answer said to. `read` returns that wait
 * and throws when it got no answer. One read runs at a time; `again` replaces
 * it. Coming back online after a failure reads at once.
 *
 * While `told` is true somebody calls `changed` when there is something new, and
 * the time that the answer said is only used if that ends: call `lost` then. */
export function repeat(read: (signal: AbortSignal) => Promise<unknown>, failed: (failure: unknown) => void, told = () => false) {
  let request = new AbortController(), cancel = () => {}, down = false;
  // `missed`: something changed during the read, which may be too old to have it.
  let reading = false, missed = false, overdue = false;
  async function again() {
    cancel(); request.abort();
    const { signal } = request = new AbortController();
    reading = true; missed = overdue = false;
    // What changed before the connection was there has not been told of.
    const heard = told();
    let wait = FALLBACK_MS;
    try { wait = waitOf(await read(signal)); down = false; }
    catch (failure) {
      if (signal.aborted) return;
      down = true; failed(failure);
    }
    if (signal.aborted) return;
    reading = false;
    if (missed && !down) { void again(); return; }
    cancel = after(wait, () => { if (heard && !down && told()) overdue = true; else void again(); });
  }
  const online = () => { if (down) void again(); };
  globalThis.addEventListener?.('online', online);
  void again();
  return {
    again: () => void again(),
    changed() { if (reading) missed = true; else void again(); },
    lost() { if (overdue) void again(); },
    stop() { cancel(); request.abort(); globalThis.removeEventListener?.('online', online); },
  };
}
