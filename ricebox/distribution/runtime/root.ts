// A root as a page runs it: its index and its machine fetched, checked and kept, and the Workers that run it
// (guest/guest.worker.ts). What is the product's, the product says (RootConfig).
import {blobAsset, readReleaseIndex, releaseIndexAsset, type About, type Blob, type Index, type StoredBlob} from '../format/manifest.ts';
import {readMachine, readWarm, WARM, type MachineAssets, type WarmAssets} from '../format/machine.ts';
import {createAssetCache} from './release/cache.ts';
import {download as fetchFile, Fatal, type Check, type Options} from './release/download.ts';
import {trackTransfers, type AssetProgress, type Stage} from './release/progress.ts';
import {readyWorkerSlot} from './worker-owner.ts';
import type {Ready} from './guest/guest.worker.ts';
export type {Start} from './guest/guest.worker.ts';
export type {Stage} from './release/progress.ts';
export type {About, Blob, Index} from '../format/manifest.ts';
export {BOX} from './guest/box.ts';

export interface RootConfig {
  base: string;
  /** Where the page notes when each kept file was last used. */
  usedKey: string;
  oldKeys?: readonly string[];
  oldCaches?: readonly string[];
  message: NonNullable<Options['message']>;
  missing(): string;
  errorText(error: unknown): string;
}
/** A box as it is written for muk (../src/bundle.rs): config.json, and the words muk is run with. */
export interface Box { config: string; words: string[] }
/** A root loaded: what every Worker of it is made ready with. */
export interface Webroot extends Omit<Ready, 'type'> { about: About }

export function createRoot(config: RootConfig) {
  const BASE = config.base;
  const {whole, worker: checker, checked, kept, keep, keptWebroot, forgetOthers} = createAssetCache(config);
  const download: typeof fetchFile = (url, expect, progress, options) => fetchFile(url, expect, progress, {message: config.message, ...options});

  const watchers = new Set<(stage: Stage) => void>();
  let last: Stage = {at: 'prepare'};
  const tell = (stage: Stage) => { last = stage; for (const watch of [...watchers]) watch(stage); };
  /** Hear where loading is (at once, then as it moves); returns how to stop. */
  function watchLoad(watch: (stage: Stage) => void): () => void {
    watchers.add(watch);
    watch(last);
    return () => watchers.delete(watch);
  }

  /** A description beside the root that a build may not carry (a server without it answers 404, or with the page itself). */
  async function carried<T>(name: string): Promise<T | null> {
    const r = await fetch(`${BASE}${name}`, {cache: 'no-cache'});
    if (r.status === 404 || !r.headers.get('content-type')?.includes('json')) { await r.body?.cancel(); return null; }
    if (!r.ok) throw new Fatal(`${name}: ${r.status}`);
    return await r.json() as T;
  }
  /** Release metadata for views that also support an application with no installed root. */
  const about = () => carried<About>('webroot.json');

  /** A download's check, off the page's thread: the bytes joined are the download's own, lent. */
  const offThread: Check = bytes => checked(bytes, false, true);
  /** A verified file of the release, from what is kept or from the network. */
  async function stored({path, sha256, size}: StoredBlob, progress?: AssetProgress): Promise<Uint8Array> {
    const url = `${BASE}${path}`;
    let bytes = await kept(url, sha256);
    if (bytes && bytes.byteLength !== size) throw new Fatal(`webroot: ${path} has the wrong size`);
    if (!bytes) void keep(url, bytes = await download(url, {sha256, size}, progress, {check: offThread}));
    progress?.verified();
    return bytes;
  }
  /** A blob unpacked. A copy is, as what was fetched may be on its way to be kept. */
  const unpacked = async (blob: Blob, progress?: AssetProgress) => unpack(blob, await stored(blobAsset(blob), progress));
  async function unpack(blob: Blob, packed: Uint8Array): Promise<Uint8Array> {
    const {bytes} = await checked(packed, true, false);
    if (bytes.length !== blob.bytes) throw new Fatal(`webroot: ${blob.path} is not what its index says`);
    return bytes;
  }
  async function described<T>(name: string): Promise<T> {
    const bytes = await download(`${BASE}${name}`, {}, undefined, {attempts: 4});
    try { return JSON.parse(new TextDecoder().decode(bytes)) as T; } catch { throw new Fatal(config.missing()); }
  }

  // The index is read once at a time, however many ask.
  const reading = new Map<string, Promise<Uint8Array>>();
  function indexBytes(asset: StoredBlob): Promise<Uint8Array> {
    // A descriptor that says another size is another claim, and is checked by itself.
    const key = `${asset.sha256}:${asset.size}`;
    let bytes = reading.get(key);
    if (!bytes) {
      reading.set(key, bytes = stored(asset));
      const clear = () => { reading.delete(key); };
      void bytes.then(clear, clear);
    }
    return bytes;
  }
  const readIndex = async (about: About) => readReleaseIndex(await indexBytes(releaseIndexAsset(about)), about);
  let indexing: Promise<Index | null> | null = null;
  /** The authenticated index for consumers that do not start a guest. */
  const rootIndex = () => (indexing ??= (async () => {
    const said = await about();
    return said && readIndex(said);
  })().catch(error => { indexing = null; throw error; }));

  let loading: Promise<Webroot> | null = null;
  /** The root for a guest, once per page; again after a failure. */
  const load = (): Promise<Webroot> => (loading ??= (async () => {
    checker(); // started now rather than at the first check
    const about = await described<About>('webroot.json');
    const [index, saved] = await Promise.all([readIndex(about), carried<WarmAssets>(WARM)]);
    // A root released before it carried a machine is served with one beside it.
    const machine = readMachine(index.machine ?? await described<MachineAssets>('machine.json'));
    const warm = saved && readWarm(saved, machine), {compiler, decoder, kernel, init, muk} = machine;
    // Larger than what starts the same machine, so the first visit does not wait for it.
    const savedBlobs = warm ? [warm.state, warm.code] : [];
    const here = await Promise.all(savedBlobs.map(({path, sha256}) => kept(`${BASE}${path}`, sha256)));
    const [state, code] = here, goesOn = warm && state && code;
    later = goesOn ? [] : savedBlobs;
    const needed = [compiler, decoder, muk, ...(goesOn ? [] : [kernel, init])];
    const progress = trackTransfers(needed, tell);
    try {
      const part = (blob: Blob) => unpacked(blob, progress.forBlob(blob));
      const compiled = async (bytes: Promise<Uint8Array>) => WebAssembly.compile(await bytes as BufferSource);
      const start = goesOn ? Promise.all([unpack(warm.state, state), compiled(unpack(warm.code, code))])
          // Held by the browser, not by the page: each Worker reads its own copy.
          .then(([state, code]) => ({state: new globalThis.Blob([state as BlobPart]), code, handles: warm.handles}))
        : Promise.all([part(kernel), part(init)]).then(([kernel, init]) => ({kernel, init}));
      const parts = await Promise.all([compiled(part(compiler)), part(decoder), part(muk), start]);
      const live = new Set([about.index, ...needed, ...savedBlobs].map(({path}) => whole(`${BASE}${path}`)));
      void forgetOthers(url => live.has(url));
      tell({at: 'ready'});
      return {about, root: {index, url: new URL(BASE, location.href).href}, machine: {compiler: parts[0], decoder: parts[1], muk: parts[2], start: parts[3]}};
    } finally { progress.stop(); }
  })().catch(error => {
    loading = null;
    tell({at: 'failed', message: config.errorText(error)});
    throw error;
  }));

  /** The saved machine's blobs, where this visit had to start one itself. */
  let later: Blob[] = [];
  /** Fetch them for the next visit, when nothing waits for the network. */
  function keepSaved(): void {
    const blobs = later;
    later = [];
    const {connection} = navigator as Navigator & {connection?: {saveData?: boolean}};
    if (!connection?.saveData) for (const blob of blobs) void stored(blobAsset(blob)).catch(() => {});
  }

  /** A Worker with the root's machine started in it. */
  function worker({root, machine}: Omit<Webroot, 'about'>, rehearsal?: Box): Worker {
    const made = new Worker(new URL('./guest/guest.worker.ts', import.meta.url), {type: 'module'});
    made.postMessage({type: 'ready', root, machine, rehearsal} satisfies Ready);
    return made;
  }
  // One machine may wait, started, for the box it will run.
  const spare = readyWorkerSlot();
  return {watchLoad, about, keptWebroot, rootIndex, load, worker, keepSaved,
    /** Ready a machine, and have it run a box like the one it will be asked for. */
    readyWorker(root: Webroot, rehearsal?: Box) { if (!spare.current) spare.put(worker(root, rehearsal)); },
    /** The machine readied, or none. */
    takeReady: spare.take,
  };
}
