// Fetching a release's files (its index, the translator, the programs translated ahead) through
// whatever lies between the page and its server: a proxy may cut a transfer midway, stall it, or
// answer with an error for a moment. A download here keeps what it has,
// notices a stall instead of waiting forever, continues from the byte it
// reached (a Range request, guarded so two versions are never spliced), and
// accepts the result only when it is exactly the file the manifest names.

const messages = {
  remainder: 'Failed to receive remainder', size: 'Size mismatch', content: 'Content mismatch',
  timeout: 'Connection timed out', connection: 'Connection lost', load: 'Failed to load',
} as const;
/** Download messages available for the application to translate. */
export const DOWNLOAD_MESSAGES = Object.values(messages);
export type DownloadMessage = (typeof DOWNLOAD_MESSAGES)[number];

interface Expect { size?: number; sha256?: string }

export interface Progress {
  /** Bytes received so far; may go back to 0 when a server cannot continue. */
  bytes(got: number): void;
  /** The transfer broke and will be taken up again: which attempt is next, and why. */
  retry(attempt: number, why: string): void;
  /** No byte has come for this many seconds (said each second, from the second). */
  waiting?(seconds: number): void;
}

export interface Options {
  message?: (key: DownloadMessage) => string;
  /** No byte for this long counts as broken. */
  stallMs?: number;
  /** Tries in all, the first included. */
  attempts?: number;
  /** Wait before the n-th retry (n from 1). */
  backoff?: (n: number) => number;
  fetch?: typeof fetch;
  /** How the bytes are checked against their sha256 (userland.ts does it off the page's thread). */
  check?: Check;
  /** Bound untrusted response bytes before retaining them, even across retries. */
  maxBytes?: number;
  /** Close outstanding I/O and backoff when the owning loader is retired. */
  signal?: AbortSignal;
  /** Do not leave acquired but unauthenticated bytes for a future request. */
  retainPartial?: boolean;
  /** Notify a shared acquisition owner before waiting for a terminal HTTP body's cleanup. */
  onFatalResponse?: (failure: Fatal) => void;
}

/** `bytes`' SHA-256, and the bytes (another view of them when they were lent away to be checked). */
export type Check = (bytes: Uint8Array) => Promise<{sha256: string; bytes: Uint8Array}>;
const here: Check = async (bytes) => ({sha256: await digest(bytes), bytes});

/** A failure that another try would not change (the file is missing, refused…). */
export class Fatal extends Error {}

/** What a broken download had, kept for the next try in this page. */
interface Partial { parts: Uint8Array[]; got: number; validator: string | null }
const partials = new Map<string, Partial>();

const join = (parts: Uint8Array[], got: number) => {
  const out = new Uint8Array(got);
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
};

export async function digest(bytes: Uint8Array): Promise<string> {
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes as BufferSource));
  return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  signal?.throwIfAborted();
  return new Promise((resolve, reject) => {
    const abort = () => {
      clearTimeout(timer);
      reject(signal?.reason);
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', abort);
      resolve();
    }, ms);
    signal?.addEventListener('abort', abort, {once: true});
  });
}
const transient = (status: number) => status === 408 || status === 425 || status === 429 || status >= 500;

/**
 * `url`'s bytes, taken up again after a cut or stall from where they
 * stopped, and checked against `expect` when it is given.
 */
export async function download(url: string, expect: Expect = {}, progress?: Progress, options: Options = {}): Promise<Uint8Array> {
  const t = options.message ?? ((key: DownloadMessage) => key);
  const {stallMs = 10_000, attempts = 6, backoff = (n) => Math.min(8000, 500 * 2 ** (n - 1)),
    fetch: get = fetch, check = here, maxBytes, signal, retainPartial = true} = options;
  signal?.throwIfAborted();
  if (maxBytes !== undefined && (!Number.isSafeInteger(maxBytes) || maxBytes < 0)) throw new RangeError('invalid download byte cap');
  // What a download of `url` before this one had, taken as this one's own while it runs: another of the same file
  // meanwhile (File's tree and a Prompt starting both read why's index) starts its own. The two writing into one
  // joined each other's pieces, failed the size check on every try, and gave up after some 16 s.
  const state = (retainPartial ? partials.get(url) : undefined) ?? {parts: [], got: 0, validator: null};
  if (retainPartial) partials.delete(url);
  const reset = () => { state.parts = []; state.got = 0; state.validator = null; progress?.bytes(0); };
  let why = '';
  for (let attempt = 1; attempt <= attempts; attempt++) {
    signal?.throwIfAborted();
    if (attempt > 1) {
      progress?.retry(attempt, why);
      await sleep(backoff(attempt - 1), signal);
      signal?.throwIfAborted();
    }
    const abort = new AbortController();
    const active = signal ? AbortSignal.any([abort.signal, signal]) : abort.signal;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let lastByte = Date.now();
    const arm = () => { clearTimeout(timer); lastByte = Date.now(); timer = setTimeout(() => abort.abort(), stallMs); };
    // A quiet line is said while it is quiet, before it counts as broken:
    // each second once, even when a late tick and the next land in the same one.
    let said = 0;
    const quiet = setInterval(() => {
      const s = Math.floor((Date.now() - lastByte) / 1000);
      if (s < 2) { said = 0; return; }
      if (s > said) { said = s; progress?.waiting?.(s); }
    }, 1000);
    try {
      const headers: Record<string, string> = {};
      // Continue only against the same version: If-Range makes a server that
      // changed the file send all of it again instead of the rest.
      if (state.got && state.validator) { headers.Range = `bytes=${state.got}-`; headers['If-Range'] = state.validator; }
      else if (state.got) reset();
      arm();
      const r = await get(url, {headers, signal: active, cache: 'no-store'});
      if (signal?.aborted) { await r.body?.cancel(signal.reason).catch(() => {}); signal.throwIfAborted(); }
      if (r.status === 206) {
        const start = Number(/bytes (\d+)-/.exec(r.headers.get('Content-Range') ?? '')?.[1]);
        if (start !== state.got) { reset(); why = t(messages.remainder); await r.body?.cancel(); continue; }
      } else if (r.ok) {
        if (state.got) reset();
      } else if (transient(r.status)) {
        why = `${r.status}`; await r.body?.cancel(); continue;
      } else {
        const failure = new Fatal(`${url}: ${r.status}`);
        const cancelled = r.body?.cancel(failure).catch(() => {});
        try { options.onFatalResponse?.(failure); }
        finally { if (cancelled) await cancelled; }
        throw failure;
      }
      // A strong ETag or a date names this version; a weak one cannot guard a splice.
      // Bytes counted after a proxy's own compression are not the file's
      // offsets, so such a transfer starts over rather than continuing.
      const etag = r.headers.get('ETag');
      const encoded = (r.headers.get('Content-Encoding') ?? 'identity') !== 'identity';
      state.validator = encoded ? null : etag && !etag.startsWith('W/') ? etag : r.headers.get('Last-Modified');
      const reader = r.body!.getReader();
      let cancellation: Promise<unknown> | undefined, complete = false;
      const cancel = () => { cancellation ??= reader.cancel(active.reason).catch(() => {}); };
      active.addEventListener('abort', cancel, {once:true});
      try {
        for (;;) {
          active.throwIfAborted();
          arm();
          const {done, value} = await reader.read();
          active.throwIfAborted();
          if (done) { complete = true; break; }
          if (maxBytes !== undefined && value.byteLength > maxBytes - state.got) {
            reset();
            throw new Fatal(`${url}: ${t(messages.size)}`);
          }
          state.parts.push(value);
          state.got += value.length;
          progress?.bytes(state.got);
        }
      } finally {
        active.removeEventListener('abort', cancel);
        if (!complete) cancel();
        await cancellation;
        reader.releaseLock();
      }
      clearTimeout(timer);
      let bytes: Uint8Array = join(state.parts, state.got);
      if (expect.size !== undefined && bytes.length !== expect.size) { reset(); why = t(messages.size); continue; }
      if (expect.sha256) {
        let checked: Awaited<ReturnType<Check>>;
        try { checked = await check(bytes); }
        catch (error) {
          // The complete transfer was not verified. An HTTP range from EOF
          // cannot recover bytes that may have been lent to a failed checker.
          reset();
          throw error;
        }
        bytes = checked.bytes;
        if (checked.sha256 !== expect.sha256) { reset(); why = t(messages.content); continue; }
      }
      signal?.throwIfAborted();
      if (retainPartial) partials.delete(url);
      return bytes;
    } catch (e) {
      signal?.throwIfAborted();
      if (e instanceof Fatal) { if (retainPartial) partials.delete(url); throw e; }
      why = abort.signal.aborted ? t(messages.timeout) : t(messages.connection);
    } finally {
      // Every way out of a try (done, continue, broken) stops its clocks.
      clearTimeout(timer);
      clearInterval(quiet);
    }
  }
  // What came is kept: the next try in this page continues from it.
  if (retainPartial) partials.set(url, state);
  throw new Error(why || t(messages.load));
}
