/** Host facilities shared by Ricebox runtimes. No guest instructions or syscalls execute here. */
const node = typeof process !== 'undefined' && typeof process.getBuiltinModule === 'function' ? process : undefined;
export const isNode = node !== undefined;
export function builtin<T>(name: string): T | null {
  return (node?.getBuiltinModule(name) as T | undefined) ?? null;
}
export async function nodeThreads(): Promise<typeof import('node:worker_threads') | null> {
  return builtin('node:worker_threads');
}
export function said(name: string): string | undefined { return node?.env[name] || undefined; }

export const began = performance.timeOrigin;
export function steady(): number { return performance.now(); }
export function epoch(): number { return Date.now(); }

export function isShared(buffer: ArrayBufferLike): buffer is SharedArrayBuffer {
  return typeof SharedArrayBuffer !== 'undefined' && buffer instanceof SharedArrayBuffer;
}
export function canRunApart(): boolean {
  return typeof SharedArrayBuffer !== 'undefined' && typeof Atomics.waitAsync === 'function' &&
    (isNode || globalThis.crossOriginIsolated === true);
}
export const mayWait = (() => {
  if (!canRunApart()) return false;
  try { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 0); return true; }
  catch { return false; } // A browser window may share memory but never block.
})();

function os() { return builtin<typeof import('node:os')>('node:os'); }
export function processors(): number {
  const count = os()?.availableParallelism() ?? globalThis.navigator?.hardwareConcurrency;
  return count && Number.isFinite(count) ? Math.max(1, Math.min(64, Math.floor(count))) : 1;
}
export function memory(): number | null {
  const navigator = globalThis.navigator as (Navigator & {deviceMemory?: number}) | undefined;
  const amount = os()?.totalmem() ?? (navigator?.deviceMemory ?? 0) * 2 ** 30;
  return Number.isFinite(amount) && amount > 0 ? amount : null;
}

export interface Room { total: number; free: number }
export function roomNow(directory: string): Room | null {
  const fs = builtin<typeof import('node:fs')>('node:fs');
  if (!fs) return null;
  try {
    const {bsize, blocks, bavail} = fs.statfsSync(directory);
    return {total: blocks * bsize, free: bavail * bsize};
  } catch { return null; }
}
export async function roomLater(): Promise<Room | null> {
  if (isNode || !globalThis.navigator?.storage) return null;
  try {
    const {quota, usage} = await globalThis.navigator.storage.estimate();
    if (quota === undefined || usage === undefined) return null;
    return {total: quota, free: Math.max(0, quota - usage)};
  } catch { return null; }
}

export function random(length: number): Uint8Array<ArrayBuffer> {
  return globalThis.crypto.getRandomValues(new Uint8Array(length));
}
export async function sha256(bytes: Uint8Array): Promise<Uint8Array<ArrayBuffer>> {
  // SubtleCrypto accepts ordinary backed input, not SharedArrayBuffer.
  const input = bytes.buffer instanceof ArrayBuffer ? bytes as Uint8Array<ArrayBuffer> : Uint8Array.from(bytes);
  return new Uint8Array(await globalThis.crypto.subtle.digest('SHA-256', input));
}

export async function kept(name: string): Promise<(url: string) => Promise<Uint8Array<ArrayBuffer> | null>> {
  const cache = await globalThis.caches?.open(name).catch(() => undefined);
  return async url => {
    if (!cache) return null;
    try {
      const response = await cache.match(url);
      return response?.ok ? new Uint8Array(await response.arrayBuffer()) : null;
    } catch { return null; }
  };
}

interface RangeResponse { status: number; bytes: Uint8Array<ArrayBuffer> }
function rangeHeader(offset: number, length: number): string {
  const end = offset + length;
  if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(length) || !Number.isSafeInteger(end) || offset < 0 || length <= 0)
    throw new RangeError('expected a nonempty byte range');
  return 'bytes=' + offset + '-' + (end - 1);
}
/** No byte for `quiet` milliseconds is a failure, not a wait. */
export async function range(url: string, offset: number, length: number, quiet = 10_000): Promise<RangeResponse> {
  const headers = {Range: rangeHeader(offset, length)}, stop = new AbortController();
  const stalled = () => stop.abort(new Error(`${url}: nothing came for ${quiet} ms`));
  let timer = setTimeout(stalled, quiet);
  try {
    const response = await fetch(url, {headers, signal: stop.signal});
    const parts: Uint8Array[] = [];
    let got = 0;
    if (response.body) for (const reader = response.body.getReader();;) {
      const {done, value} = await reader.read();
      if (done) break;
      clearTimeout(timer);
      timer = setTimeout(stalled, quiet);
      parts.push(value);
      got += value.length;
    }
    const bytes = new Uint8Array(got);
    got = 0;
    for (const part of parts) { bytes.set(part, got); got += part.length; }
    return {status: response.status, bytes};
  } finally { clearTimeout(timer); }
}
/** One native XHR, with its own response buffer. No response view is cached or shared by this host port. */
export function rangeNow(url: string, offset: number, length: number): RangeResponse {
  // Blocking pack I/O belongs to the explicitly chosen browser execution worker.
  if (typeof XMLHttpRequest === 'undefined' || typeof document !== 'undefined')
    throw new Error('synchronous byte ranges require a browser worker');
  const xhr = new XMLHttpRequest();
  xhr.open('GET', url, false);
  xhr.responseType = 'arraybuffer';
  xhr.setRequestHeader('Range', rangeHeader(offset, length));
  xhr.send();
  return {status: xhr.status, bytes: new Uint8Array(xhr.response as ArrayBuffer)};
}
