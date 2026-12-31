import { client } from './generated/client.gen.ts';
import type { ApiError, ApiErrorCode } from './generated/types.gen.ts';

// Same-origin HTTP, and a native EventSource for change notifications.
// The SDK otherwise chooses auto parsing based on the content type; our
// existing JSON APIs always require JSON (including a meaningful zero).
client.setConfig({ parseAs: 'json' });

type Result<T> = { data?: T; error?: unknown; response?: Response };

/** An answer without usable data. Its message can be shown to the user. `code`
 * is null when it is not an error of the API's own, such as one from a proxy. */
export class ApiFailure extends Error {
  readonly status: number;
  readonly code: ApiErrorCode|null;
  constructor(status: number, answer: unknown) {
    const error = isApiError(answer) ? answer : null;
    super(error?.message ?? `Data unavailable (${status}).`);
    this.name = 'ApiFailure'; this.status = status; this.code = error?.code ?? null;
  }
}
function isApiError(answer: unknown): answer is ApiError {
  return typeof answer === 'object' && answer !== null
    && 'code' in answer && typeof answer.code === 'string' && 'message' in answer && typeof answer.message === 'string';
}

/** Why something could not be read, in a sentence for the user. */
export function reasonOf(failure: unknown): string {
  if (!(failure instanceof Error)) return 'Data unavailable.';
  // The browser's own words for these differ and say little.
  if (failure.name === 'TimeoutError') return 'The server did not answer in time.';
  if (failure instanceof SyntaxError) return 'The server gave an answer that cannot be read.';
  return failure.message || 'Data unavailable.';
}

/** The data of a successful answer. Throws an `ApiFailure` for any other. */
export function requireData<T>({ data, error, response }: Result<T>): T {
  // The generated client catches network, abort and JSON parsing errors.
  // Propagate these rather than hiding them behind a generic HTTP message.
  // A type error here is the browser's for a connection that failed or broke off.
  if (error instanceof TypeError) throw new Error('The server cannot be reached.', { cause: error });
  if (!response || (response.ok && error !== undefined)) throw error ?? new Error('Data unavailable.');
  if (!response.ok || data == null || response.status === 204 || response.headers.get('Content-Length') === '0'
      || (typeof data === 'object' && !Array.isArray(data) && Object.keys(data).length === 0))
    throw new ApiFailure(response.status, error);
  return data;
}

/** The live views have a bounded timeout (longer for the slower history read). */
export async function dashboardData<T>(signal: AbortSignal, read: (signal: AbortSignal) => Promise<Result<T>>, seconds = 60): Promise<T> {
  return requireData(await read(AbortSignal.any([signal, AbortSignal.timeout(seconds * 1000)])));
}
