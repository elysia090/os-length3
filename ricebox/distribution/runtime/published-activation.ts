import {ACTIVATION_MAX, readLaunch, readPublishedActivation} from '../format/activation.ts';
import type {StoredBlob} from '../format/manifest.ts';
import {compilePublished, loadPublishedImage} from './deployed-code.ts';
import {createAssetCache} from './asset-cache.ts';
import {digest, download} from './download.ts';
import {inflateExact} from './framed-aot.ts';
import {authenticatePublishedSeed} from './published-seed.ts';

/** A single checked launch envelope names independent assets up front. No
 * whole file inventory, duplicate deployment authority or worker handoff. */
export async function loadPublishedActivation(value: unknown, base: string, shared: boolean,
                                             outer: AbortSignal, get: typeof fetch = fetch) {
  const {body, sha256} = readPublishedActivation(value), bytes = new TextEncoder().encode(body);
  outer.throwIfAborted();
  if (bytes.length > ACTIVATION_MAX) throw new Error('Bad published bootstrap digest');
  const digestValue = await digest(bytes);
  outer.throwIfAborted();
  if (digestValue !== sha256) throw new Error('Bad published bootstrap digest');
  const launch = readLaunch(body), root = launch.root;
  const stop = new AbortController();
  const signal = AbortSignal.any([outer, stop.signal, AbortSignal.timeout(60_000)]);
  signal.throwIfAborted();
  const cache = createAssetCache({base, usedKey: '', checkSignal: signal, inlineCheck: true});
  const opened = cache.open();
  async function exact(asset: StoredBlob): Promise<Uint8Array<ArrayBuffer>> {
    const url = new URL(asset.path, base).href;
    const shelf = await opened, cached = await shelf?.match(url).catch(() => undefined);
    const options = {signal, maxBytes: asset.size, retainPartial: false};
    if (cached && shelf) {
      try { return await download(url, asset, undefined, {...options, attempts: 1, fetch: async () => cached}) as Uint8Array<ArrayBuffer>; }
      catch {
        signal.throwIfAborted();
        if (await shelf.delete(url).catch(() => false)) cache.gone(shelf, url);
      }
    }
    const result = await download(url, asset, undefined, {...options, fetch: get,
      onFatalResponse: failure => stop.abort(failure)});
    signal.throwIfAborted();
    if (shelf) void cache.keep(url, result);
    return result as Uint8Array<ArrayBuffer>;
  }
  const support = exact(root.translator).then(async bytes => WebAssembly.compile(await inflateExact(bytes, root.translator.bytes, signal)));
  const maker = exact(root.maker).then(async bytes => ({bytes, ...await compilePublished(bytes, shared)}));
  const first = launch.first && loadPublishedImage(launch.first.wasm, shared, base, cache, signal, get, exact);
  const seedWork = authenticatePublishedSeed(launch.seed, outer, signal);
  const jobs = [support, maker, first, seedWork] as const;
  try {
    const [translator, maker, image, seed] = await Promise.all(jobs);
    signal.throwIfAborted();
    return {generation: root.generation, base, shared, launch, translator, maker, image, seed, owner: outer};
  } catch (error) {
    const reason = signal.aborted ? signal.reason : error;
    stop.abort(reason);
    await Promise.allSettled(jobs);
    throw reason;
  }
}
