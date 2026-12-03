/**
 * Transactions for the browser worker's local volume. The caller opens and authorizes it.
 * Strict durability requests do not prevent browser eviction.
 */
export interface Layout {nodes: string; data: string; meta: string; generation: IDBValidKey}
export interface Entry {path: string; kind: string; data?: Uint8Array; size?: number}
export interface Changes {put: Entry[]; removed: string[]}

/** Request success alone is not commit success; callers that promise a saved write must await finished. */
export const asked = <T>(r: IDBRequest<T>) => new Promise<T>((resolve, reject) => {
  r.onsuccess = () => resolve(r.result);
  r.onerror = () => reject(r.error);
});
export const finished = (tx: IDBTransaction) => new Promise<void>((resolve, reject) => {
  tx.oncomplete = () => resolve();
  // A request's error bubbles here before the transaction finishes aborting. Only the terminal events release
  // the caller: running a synchronous guest on `error` could block the abort and its other storage readers.
  tx.onabort = () => reject(tx.error ?? new Error('the write was abandoned'));
});

/** A read and the transaction ending, before a synchronous guest may block this thread again. */
export async function whole<T>(tx: IDBTransaction, request: IDBRequest<T>): Promise<T> {
  const result = asked(request).then(value => ({value}), error => ({error}));
  await finished(tx);
  const outcome = await result;
  if ('error' in outcome) throw outcome.error;
  return outcome.value;
}

export class StaleVolume extends Error {
  constructor() { super('the disk changed since it was read'); this.name = 'StaleVolume'; }
}

const volumeStores = (layout: Layout): string[] => [layout.nodes, layout.data, layout.meta];

async function complete<T>(tx: IDBTransaction, work: () => Promise<T>): Promise<T> {
  const done = finished(tx);
  try {
    const value = await work();
    await done;
    return value;
  } catch (error) {
    try { tx.abort(); } catch { /* it already ended */ }
    await done.catch(() => {});
    throw error;
  }
}

function applyChanges(tx: IDBTransaction, layout: Layout, changes: Changes, replacing = true) {
  const nodes = tx.objectStore(layout.nodes), data = tx.objectStore(layout.data);
  for (const path of changes.removed) { nodes.delete(path); data.delete(path); }
  for (const {data: bytes, ...entry} of changes.put) {
    if (entry.kind === 'file') {
      if (!(bytes instanceof Uint8Array)) throw new TypeError('disk: changed file has no bytes');
      nodes.put({...entry, size: bytes.length});
      data.put({path: entry.path, data: bytes});
    } else { nodes.put(entry); if (replacing) data.delete(entry.path); }
  }
}

/**
 * Atomically replace changed entries and advance the volume's generation. Compare inside the write transaction,
 * not only under a host lock: another writer cannot publish an old snapshot over a newer one. Node metadata is
 * opaque apart from path/kind/data/size, so filesystem-specific modes, links and times survive unchanged.
 * No database creation, owner lookup, automatic persistence, cache fallback or deletion of the volume occurs here.
 */
export async function commit(db: IDBDatabase, layout: Layout, changes: Changes, expected: number): Promise<number> {
  if (!Number.isSafeInteger(expected) || expected < 0 || expected === Number.MAX_SAFE_INTEGER) throw new RangeError('disk: invalid generation');
  const tx = db.transaction(volumeStores(layout), 'readwrite', {durability: 'strict'});
  return complete(tx, async () => {
    const meta = tx.objectStore(layout.meta);
    const current = await asked(meta.get(layout.generation));
    if ((current ?? 0) !== expected) throw new StaleVolume();
    applyChanges(tx, layout, changes);
    meta.put(expected + 1, layout.generation);
    return expected + 1;
  });
}

async function pristine(tx: IDBTransaction, layout: Layout): Promise<boolean> {
  // Empty is not pristine: a committed deletion, or a partial carry by an older build, must not be undone.
  if (await asked(tx.objectStore(layout.meta).get(layout.generation)) !== undefined) return false;
  const first = (name: string) => asked(tx.objectStore(name).getAllKeys(undefined, 1));
  const [nodes, data] = await Promise.all([first(layout.nodes), first(layout.data)]);
  return nodes.length === 0 && data.length === 0;
}

const LEGACY_NODES = 16_384, LEGACY_BYTES = 64 << 20;

async function legacyEntries(source: IDBDatabase, layout: Layout): Promise<Entry[]> {
  const tx = source.transaction([layout.nodes, layout.data]);
  return complete(tx, async () => {
    const nodes: Entry[] = await asked(tx.objectStore(layout.nodes).getAll(undefined, LEGACY_NODES + 1));
    if (nodes.length > LEGACY_NODES) throw new RangeError('legacy volume has too many entries for automatic import');
    let bytes = 0;
    for (const node of nodes) {
      if (typeof node.path !== 'string' || !node.path || !['dir', 'file', 'link'].includes(node.kind)) {
        throw new Error('legacy volume contains an invalid node');
      }
      if (node.kind !== 'file') continue;
      const size = node.size;
      if (typeof size !== 'number' || !Number.isSafeInteger(size) || size < 0) throw new Error('legacy file has no valid size');
      if (size > LEGACY_BYTES - bytes) throw new RangeError('legacy volume is too large for automatic import');
      bytes += size;
    }
    // Read only the bodies named by this one source view. No independent old META or orphan value is imported.
    const data = tx.objectStore(layout.data);
    return Promise.all(nodes.map(async node => {
      if (node.kind !== 'file') return node;
      const saved: {data?: Uint8Array} | undefined = await asked(data.get(node.path));
      if (!(saved?.data instanceof Uint8Array) || saved.data.byteLength !== node.size) throw new Error('legacy file bytes do not match its node');
      return {...node, data: saved.data};
    }));
  });
}

/** Adopt one bounded legacy view into a truly pristine destination. No merging, legacy deletion, or counter copy. */
export async function importPristineVolume(db: IDBDatabase, layout: Layout, openLegacy: () => Promise<IDBDatabase | null>): Promise<boolean> {
  const probe = db.transaction(volumeStores(layout));
  if (!await complete(probe, () => pristine(probe, layout))) return false;
  const source = await openLegacy();
  if (!source) return false;
  let entries: Entry[];
  try { entries = await legacyEntries(source, layout); } finally { source.close(); }
  const tx = db.transaction(volumeStores(layout), 'readwrite', {durability: 'strict'});
  return complete(tx, async () => {
    if (!await pristine(tx, layout)) return false; // An editor or another opener may have won while we read.
    applyChanges(tx, layout, {put: entries, removed: []}, false);
    tx.objectStore(layout.meta).put(1, layout.generation);
    return true;
  });
}
