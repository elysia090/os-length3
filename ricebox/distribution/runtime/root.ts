// A root as a page runs it: its index and its machine fetched, checked and kept, and the Workers that run it
// (guest/guest.worker.ts). What is the product's, the product says (RootConfig).
import {blobAsset, readReleaseIndex, releaseIndexAsset, type About, type Blob, type Index, type StoredBlob} from '../format/manifest.ts';
import {PARTS, readMachine, type MachineAssets} from '../format/machine.ts';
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

  /** Release metadata for views that also support an application with no installed root. */
  async function about(): Promise<About | null> {
    const r = await fetch(`${BASE}webroot.json`, {cache: 'no-cache'});
    // This build carries none (a server without it answers 404, or with the page itself).
    if (r.status === 404 || !r.headers.get('content-type')?.includes('json')) { await r.body?.cancel(); return null; }
    if (!r.ok) throw new Fatal(`webroot.json: ${r.status}`);
    return await r.json() as About;
  }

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
  async function unpacked(blob: Blob, progress?: AssetProgress): Promise<Uint8Array> {
    const {bytes} = await checked(await stored(blobAsset(blob), progress), true, false);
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
    const index = await readIndex(about);
    // A root released before it carried a machine is served with one beside it.
    const machine = readMachine(index.machine ?? await described<MachineAssets>('machine.json'));
    const progress = trackTransfers(PARTS.map(name => machine[name]), tell);
    try {
      const part = (name: keyof MachineAssets) => unpacked(machine[name], progress.forBlob(machine[name]));
      const [compiler, decoder, kernel, init, muk] = await Promise.all([
        part('compiler').then(bytes => WebAssembly.compile(bytes as BufferSource)), part('decoder'), part('kernel'), part('init'), part('muk')]);
      const live = new Set([about.index.path, ...PARTS.map(name => machine[name].path)].map(path => whole(`${BASE}${path}`)));
      void forgetOthers(url => live.has(url));
      tell({at: 'ready'});
      return {about, root: {index, url: new URL(BASE, location.href).href}, machine: {compiler, decoder, kernel, init, muk}};
    } finally { progress.stop(); }
  })().catch(error => {
    loading = null;
    tell({at: 'failed', message: config.errorText(error)});
    throw error;
  }));

  /** A Worker with the root's machine started in it. */
  function worker({root, machine}: Omit<Webroot, 'about'>): Worker {
    const made = new Worker(new URL('./guest/guest.worker.ts', import.meta.url), {type: 'module'});
    made.postMessage({type: 'ready', root, machine} satisfies Ready);
    return made;
  }
  // One machine may wait, started, for the box it will run.
  const spare = readyWorkerSlot();
  return {watchLoad, about, keptWebroot, rootIndex, load, worker,
    readyWorker(root: Webroot) { if (!spare.current) spare.put(worker(root)); },
    /** The machine readied, or none. */
    takeReady: spare.take,
  };
}
