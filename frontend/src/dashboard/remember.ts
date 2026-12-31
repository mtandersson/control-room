/** The visitor's choices, kept in this browser between visits. Nothing is sent
 * anywhere, and a browser that refuses storage just starts from the defaults. */
const PREFIX = 'control-room.choice.';
const store = (): Storage|null => { try { return globalThis.localStorage ?? null; } catch { return null; } };

/** The saved value, or `fallback` when there is none or it no longer fits. */
export function recall<T>(name: string, fallback: T, fits: (value: unknown) => boolean): T {
  try {
    const saved = store()?.getItem(PREFIX + name);
    if (saved == null) return fallback;
    const value: unknown = JSON.parse(saved);
    return fits(value) ? value as T : fallback;
  } catch { return fallback; }
}
export function remember(name: string, value: unknown): void {
  try { store()?.setItem(PREFIX + name, JSON.stringify(value)); } catch { /* full or refused */ }
}
export const oneOf = (...allowed: unknown[]) => (value: unknown) => allowed.includes(value);
export const flag = oneOf(true, false);
