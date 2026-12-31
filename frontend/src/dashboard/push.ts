/** Hears from the server when an answer has changed. */
import type { Changed } from '../api/generated/types.gen';
import { after } from './repeat.ts';

/** The server says something at least every 20 seconds. */
export const SILENCE_MS = 50_000;
/** A server that restarts is soon back, so only a longer break counts. */
export const BREAK_MS = 10_000;
const RETRY_MS = 1_000, LONGEST_RETRY_MS = 30_000;

type Source = Pick<EventSource, 'onmessage'|'onerror'|'close'>;
type Page = Pick<Document, 'hidden'|'addEventListener'|'removeEventListener'>;
const connect = (): Source => new EventSource('/api/v1/live/changes');

function isChanged(value: unknown): value is Changed {
  return value === 'europe' || value === 'sweden';
}

// OpenAPI's generated types do not validate incoming event data at runtime.
function parseChanges(data: string): Changed[] | null {
  try {
    const value: unknown = JSON.parse(data);
    return Array.isArray(value) && value.every(isChanged) ? value : null;
  } catch { return null; }
}

/** Keeps a connection open until `stop`. `changed` names the answers to read
 * again, which is all of them (`null`) after a break. `lost` says that nothing
 * will be heard for a while, and `up` whether changes are heard of. A hidden tab
 * has no connection: a browser allows only six to a server over HTTP/1.1, for
 * all its tabs, and with those taken no page could read anything. */
export function push(changed: (answers: Changed[]|null) => void, lost: () => void, open = connect, wait = after, page: Page|undefined = globalThis.document) {
  let up = false, broken = false, retry = RETRY_MS;
  let source: Source|undefined, cancelNext = () => {}, cancelLost = () => {};
  function start() {
    cancelNext();
    cancelNext = wait(SILENCE_MS, failed);
    try { source = open(); } catch { failed(); return; }
    source.onmessage = ({ data }: MessageEvent<string>) => {
      const answers = parseChanges(data);
      // Do not mistake malformed data for a heartbeat: reconnect and read all
      // snapshots again, keeping the polling fallback if the stream stays bad.
      if (answers === null) { failed(); return; }
      cancelNext(); cancelLost();
      cancelNext = wait(SILENCE_MS, failed);
      const back = broken;
      up = true; broken = false; retry = RETRY_MS;
      if (back) changed(null); else if (answers.length) changed(answers);
    };
    // The browser reconnects by itself after some failures only.
    source.onerror = failed;
  }
  function end() {
    cancelNext(); source?.close(); source = undefined;
    if (up && !broken) cancelLost = wait(BREAK_MS, () => { up = false; lost(); });
    broken = true;
  }
  function failed() {
    end();
    cancelNext = wait(retry, start);
    retry = Math.min(LONGEST_RETRY_MS, retry * 2);
  }
  function shown() {
    if (page?.hidden) end(); else if (!source) { retry = RETRY_MS; start(); }
  }
  page?.addEventListener('visibilitychange', shown);
  shown();
  return { up: () => up, stop() { cancelNext(); cancelLost(); source?.close(); page?.removeEventListener('visibilitychange', shown); } };
}
