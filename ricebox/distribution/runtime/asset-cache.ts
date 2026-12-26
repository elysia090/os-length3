// Browser Cache Storage, quota policy and off-thread integrity checks for a
// distribution's derived bytes. The loader owns which release assets are live.
import {checkAsset, type AssetReply, type AssetRequest} from './check-assets.ts';

export function createAssetCache({base, usedKey, oldKeys = [], oldCaches = []}: {
  base: string;
  usedKey: string;
  oldKeys?: readonly string[];
  oldCaches?: readonly string[];
}) {
  /** Resolve the cache name lazily so importing the package does not require a browser. */
  let cacheName: string | undefined;
  const cache = (): string => (cacheName ??= `ricebox:${new URL(base, location.href).href}`);
  /** Maximum share of the browser origin's estimated quota for this cache. */
  const SHARE = 0.25;

  // ---- what is kept: Cache Storage, by digest ----

  /** When each kept copy was last used (this browser's; lost, the oldest is simply unknown). */
  const whole = (url: string) => new URL(url, location.href).href;
  const uses = (): Record<string, number> => {
    try {
      const entries: Record<string, number> = JSON.parse(localStorage.getItem(usedKey) ?? '{}');
      // Older pages wrote both pathnames and absolute URLs. Resolve those
      // pathnames against the distribution's origin, not the embedding page.
      const baseURL = whole(base);
      return Object.fromEntries(Object.entries(entries).map(([url, at]) =>
        [url.startsWith('/') ? new URL(url, baseURL).href : whole(url), at]));
    } catch { return {}; }
  };
  const used = (url: string, at = Date.now()) => {
    try { const u = uses(); u[whole(url)] = at; localStorage.setItem(usedKey, JSON.stringify(u)); } catch { /* not remembered: it goes first */ }
  };
  /** What earlier builds kept under the names before (two caches and two notes) is let go, once a page: nothing reads it now. */
  let before: Promise<unknown> | null = null;
  const forgetBefore = () => (before ??= (async () => {
    try { for (const key of oldKeys) localStorage.removeItem(key); } catch { /* none to let go */ }
    for (const name of oldCaches) try { await caches.delete(name); } catch { /* none to let go */ }
  })());
  const open = async (): Promise<Cache | null> => {
    try { if (!('caches' in globalThis)) return null; await forgetBefore(); return await caches.open(cache()); } catch { return null; }
  };
  /**
   * The size of each kept copy, by its whole URL: read from what is kept once a page (each copy's head), then
   * followed as copies are kept and let go, so what is kept is counted without opening every copy each time.
   */
  const storedSize = (response?: Response): number => {
    const size = Number(response?.headers.get('content-length') ?? 0);
    return Number.isSafeInteger(size) && size > 0 ? size : 0;
  };
  let sizes: Promise<Map<string, number>> | null = null;
  const sizesOf = (c: Cache) => (sizes ??= (async () => {
    const m = new Map<string, number>();
    for (const r of await c.keys()) m.set(r.url, storedSize(await c.match(r)));
    return m;
  })());
  const gone = (c: Cache, url: string): void => void sizesOf(c).then((m) => m.delete(whole(url)));

  /** Start the byte-check Worker on demand; the main thread is the fallback. */
  let checker: Worker | null | undefined;
  let asking = 0;
  const answers = new Map<number, (reply: AssetReply) => void>();
  /** How long a checker with nothing to do stays: a root's assets are asked for together. */
  const IDLE_MS = 500;
  let idle: ReturnType<typeof setTimeout> | undefined;
  function restIfIdle(w: Worker) {
    clearTimeout(idle);
    if (checker === w && !answers.size) idle = setTimeout(() => {
      checker = undefined; // what is asked later starts another
      w.terminate();
    }, IDLE_MS);
  }
  function stopChecker(w: Worker, error: string) {
    if (checker !== w) return;
    clearTimeout(idle);
    checker = null;
    for (const answer of answers.values()) answer({error});
    answers.clear();
    try { w.terminate(); } catch { /* termination was not confirmed */ }
  }
  const worker = (): Worker | null => {
    if (checker !== undefined) return checker;
    try {
      const w = new Worker(new URL('./check.worker.ts', import.meta.url), {type: 'module'});
      checker = w;
      w.addEventListener('message', e => {
        if (checker !== w) return;
        const reply = e.data as AssetReply & {id: number};
        const answer = answers.get(reply.id);
        answers.delete(reply.id);
        answer?.(reply);
        restIfIdle(w);
      });
      const lost = () => stopChecker(w, 'Asset checker response lost');
      w.addEventListener('error', lost);
      w.addEventListener('messageerror', lost);
    } catch { checker = null; }
    return checker;
  };

  /** Null means sending failed before the Worker took ownership. */
  function send(to: Worker, message: AssetRequest, transfer: ArrayBuffer[]): Promise<AssetReply | null> {
    clearTimeout(idle);
    const id = ++asking;
    return new Promise(resolve => {
      answers.set(id, resolve);
      try { to.postMessage({id, ...message}, transfer); }
      catch {
        answers.delete(id);
        resolve(null);
        restIfIdle(to);
      }
    });
  }

  /**
   * Hash the bytes, optionally after decompression. A caller that lends its
   * buffer must use the returned bytes. If the Worker stops while holding that
   * buffer the check fails; without a Worker, the same check runs locally.
   */
  async function checked(bytes: Uint8Array, unpack: boolean, lend: boolean): Promise<{bytes: Uint8Array; sha256: string}> {
    const w = worker();
    if (w) {
      const own = lend && bytes.buffer instanceof ArrayBuffer && bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength;
      const buffer = own ? bytes.buffer as ArrayBuffer : new Uint8Array(bytes).buffer;
      const reply = await send(w, {bytes: buffer, unpack}, [buffer]);
      if (reply?.bytes && reply.sha256) return {bytes: new Uint8Array(reply.bytes), sha256: reply.sha256};
      // Retry locally when the original is still here. After a handoff a
      // lent buffer must have been returned explicitly before it can be used.
      if (own && reply) {
        if (!reply.bytes) throw new Error('root: a file could not be checked');
        bytes = new Uint8Array(reply.bytes);
      }
    }
    return checkAsset(bytes, unpack);
  }

  /** A kept copy of `url`, if it is still exactly the digest it was kept under. */
  async function kept(url: string, sha256: string): Promise<Uint8Array | null> {
    const c = await open();
    const r = await c?.match(url).catch(() => undefined);
    if (!c || !r) return null;
    // Not checked (its worker stopped): as if it were not kept, it is fetched again.
    const c0 = await checked(new Uint8Array(await r.arrayBuffer()), false, true).catch(() => null);
    if (!c0) return null;
    if (c0.sha256 === sha256) { used(url); return c0.bytes; }
    if (await c.delete(url).catch(() => false)) gone(c, url);
    return null;
  }

  /**
   * Keep `bytes` as `url` when the browser has room: what is kept may take a
   * share of this origin's quota, the least recently used going first to make
   * room, and what does not fit is not kept (it is fetched again next time).
   * The Worker writes it when available; the caller keeps its own copy.
   */
  function keep(url: string, bytes: Uint8Array): Promise<boolean> {
    const result = writing.then(() => store(url, bytes));
    writing = result.then(() => {}, () => {});
    return result;
  }

  // Quota admission and publication share a ledger. Serialize cache writes within
  // this loader, not downloads or checks, so two puts cannot spend the same room.
  let writing = Promise.resolve();

  async function store(url: string, bytes: Uint8Array): Promise<boolean> {
    const c = await open();
    if (!c) return false;
    const size = bytes.byteLength;
    try {
      if (!await roomFor(c, url, size)) return false;
      const w = worker();
      const reply = w ? await send(w, {keep: {url: whole(url), cache: cache(), bytes}}, []) : null;
      if (reply) {
        if (reply.size === undefined) return false;
      } else {
        await c.put(url, new Response(bytes as BlobPart, {headers: {'content-type': 'application/octet-stream', 'content-length': String(size)}}));
      }
      // If no inventory has been requested, its first scan will see this put.
      if (sizes) (await sizes).set(whole(url), size);
      used(url);
      return true;
    } catch { return false; }
  }

  /** Make room for the final size at this URL; only its net growth consumes quota. */
  async function roomFor(c: Cache, url: string, size: number): Promise<boolean> {
    const e = await navigator.storage?.estimate?.();
    if (!e?.quota) return true;
    const budget = e.quota * SHARE;
    if (size > budget) return false;

    const sizes = await sizesOf(c), key = whole(url);
    // Another page may have removed or changed a previously seen entry.
    // Credit its bytes only if this write will actually replace them.
    let previous = 0;
    if (sizes.has(key)) {
      const r = await c.match(key);
      if (r) { previous = storedSize(r); sizes.set(key, previous); }
      else sizes.delete(key);
    }
    let mine = total(sizes);
    let available = e.quota - (e.usage ?? 0);
    const growth = size - previous;
    const fits = () => growth <= Math.min(budget - mine, available);
    if (fits()) return true;
    if (available + mine < size) return false; // Not even abandoning this cache could fit it.

    const u = uses();
    const oldest = (await c.keys()).map(r => r.url).filter(k => k !== key)
      .sort((a, b) => (u[a] ?? 0) - (u[b] ?? 0));
    for (const k of oldest) {
      const bytes = storedSize(await c.match(k));
      if (!bytes || !await c.delete(k).catch(() => false)) continue;
      mine -= sizes.get(k) ?? 0;
      sizes.delete(k);
      available += bytes;
      if (fits()) return true;
    }
    return false;
  }

  function total(sizes: ReadonlyMap<string, number>): number {
    let n = 0;
    for (const bytes of sizes.values()) n += bytes;
    return n;
  }

  /** The cached byte and entry counts for the embedding host. */
  async function keptWebroot(): Promise<{bytes: number; files: number}> {
    const c = await open();
    if (!c) return {bytes: 0, files: 0};
    const sizes = await sizesOf(c);
    return {bytes: total(sizes), files: sizes.size};
  }

  /** Drop cached assets the current release does not use. */
  async function forgetOthers(live: (url: string) => boolean) {
    const c = await open();
    if (!c) return;
    for (const r of await c.keys()) if (!live(r.url) && await c.delete(r).catch(() => false)) gone(c, r.url);
    try {
      const u = uses();
      for (const k of Object.keys(u)) if (!live(k)) delete u[k];
      localStorage.setItem(usedKey, JSON.stringify(u));
    } catch { /* nothing remembered */ }
  }

  return {whole, worker, checked, kept, keep, keptWebroot, forgetOthers};
}
