/** A local historical drawer issues at most one stored query at a time.
 * Dragging replaces the wanted frame; a previous hour is never displayed as
 * the newly selected one. Retain a few exact frames, with a short TTL so a
 * later selection can pick up background backfill. */
export type HistoryKey = { zone: string; at: number };
export type HistoryState<T> = { frame: T | null; pending: boolean; error: unknown | null };
export function historyFrames<T>(
  read: (key: HistoryKey, signal: AbortSignal) => Promise<T>,
  show: (state: HistoryState<T>, key: HistoryKey) => void,
  now = () => Date.now(),
  max = 24,
  ttl = 60_000,
) {
  const keyOf = ({ zone, at }: HistoryKey) => `${zone}|${at}`;
  const cache = new Map<string, { frame: T; expires: number }>();
  let latest: HistoryKey | null = null,
    wanted: HistoryKey | null = null;
  let running: { key: HistoryKey; invalidated: boolean } | null = null;
  let closed = false;
  const controller = new AbortController();
  const hit = (key: HistoryKey) => {
    const id = keyOf(key),
      entry = cache.get(id);
    if (!entry || entry.expires <= now()) {
      cache.delete(id);
      return null;
    }
    cache.delete(id);
    cache.set(id, entry);
    return entry.frame;
  };
  const publish = (key: HistoryKey, state: HistoryState<T>) => {
    if (!closed && latest && keyOf(latest) === keyOf(key)) show(state, key);
  };
  async function run() {
    if (running || closed) return;
    while (wanted && !closed) {
      const key = wanted;
      wanted = null;
      const cached = hit(key);
      if (cached !== null) {
        publish(key, { frame: cached, pending: false, error: null });
        continue;
      }
      const request = { key, invalidated: false };
      running = request;
      try {
        const frame = await read(key, controller.signal);
        if (closed) break;
        // An explicit refresh of the same key can advance its actual data
        // cutoff even though the selected time is unchanged. The old response
        // must not be published or cached in front of the queued successor.
        if (request.invalidated) continue;
        cache.set(keyOf(key), { frame, expires: now() + ttl });
        while (cache.size > max) cache.delete(cache.keys().next().value!);
        publish(key, { frame, pending: false, error: null });
      } catch (error) {
        if (!request.invalidated) publish(key, { frame: null, pending: false, error });
      } finally {
        running = null;
      }
    }
  }
  function want(key: HistoryKey, refresh = false) {
    if (closed) return;
    const id = keyOf(key);
    latest = key;
    if (refresh) cache.delete(id);
    const cached = hit(key);
    if (cached !== null) {
      wanted = null;
      publish(key, { frame: cached, pending: false, error: null });
      return;
    }
    publish(key, { frame: null, pending: true, error: null });
    if (running && keyOf(running.key) === id) {
      if (refresh) running.invalidated = true;
      // Coalesce ordinary identical requests, but never clear a previously
      // requested forced successor while the invalidated read is in flight.
      wanted = running.invalidated ? key : null;
      return;
    }
    wanted = key;
    void run();
  }
  return {
    want,
    refresh: () => {
      if (latest) want(latest, true);
    },
    close() {
      closed = true;
      wanted = null;
      latest = null;
      controller.abort();
      cache.clear();
    },
  };
}
