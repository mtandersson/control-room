import { client } from './generated/client.gen.ts';

// Same-origin HTTP, and a native EventSource for change notifications.
// The SDK otherwise chooses auto parsing based on the content type; our
// existing JSON APIs always require JSON (including a meaningful zero).
client.setConfig({ parseAs: 'json' });

type Result<T> = { data?: T; error?: unknown; response?: Response };

/** A successful JSON response is required. Errors may be empty or plain text. */
export function requireData<T>({ data, error, response }: Result<T>, message?: string): T {
  // The generated client catches network, abort and JSON parsing errors.
  // Propagate these rather than hiding them behind a generic HTTP message.
  if (!response || (response.ok && error !== undefined)) throw error ?? new Error(message ?? 'Data unavailable.');
  if (!response.ok || data == null || response.status === 204 || response.headers.get('Content-Length') === '0'
      || (typeof data === 'object' && !Array.isArray(data) && Object.keys(data).length === 0))
    throw new Error(message ?? 'Data unavailable (' + response.status + ').');
  return data;
}

/** The live views have a bounded timeout (longer for the slower history read). */
export async function dashboardData<T>(signal: AbortSignal, read: (signal: AbortSignal) => Promise<Result<T>>, seconds = 60): Promise<T> {
  try {
    return requireData(await read(AbortSignal.any([signal, AbortSignal.timeout(seconds * 1000)])));
  } catch (failure) {
    throw failure instanceof Error && failure.name === 'TimeoutError' ? new Error('The server did not answer in time.') : failure;
  }
}
