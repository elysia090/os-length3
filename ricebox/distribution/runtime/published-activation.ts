import {bindPublishedActivation, readPublishedActivation} from '../format/activation.ts';
import {readReleaseIndex, type StoredBlob} from '../format/manifest.ts';
import {compilePublished, loadPublishedImage} from './deployed-code.ts';
import {createAssetCache} from './asset-cache.ts';
import {download} from './download.ts';
import {inflateExact} from './framed-aot.ts';

/** The execution owner alone verifies, prepares and binds a published generation.
 * From a staged declaration, the independent bodies start together. No other
 * realm sees prepared code/data or has to acknowledge readiness. */
export async function loadPublishedActivation(value: unknown, base: string, shared: boolean,
                                             outer: AbortSignal, get: typeof fetch = fetch) {
  const launch = readPublishedActivation(value);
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
      try {
        const bytes = await download(url, asset, undefined, {...options, attempts: 1, fetch: async () => cached});
        return bytes as Uint8Array<ArrayBuffer>;
      } catch {
        signal.throwIfAborted();
        if (await shelf.delete(url).catch(() => false)) cache.gone(shelf, url);
      }
    }
    const bytes = await download(url, asset, undefined, {...options, fetch: get});
    signal.throwIfAborted();
    // Any cached copy remains subordinate to the same digest on the next read.
    if (shelf) void cache.keep(url, bytes);
    return bytes as Uint8Array<ArrayBuffer>;
  }
  const index = exact(launch.release.index).then(bytes => {
    const index = readReleaseIndex(bytes, launch.release);
    return {index, ...bindPublishedActivation(launch, index)};
  });
  const support = exact(launch.translator).then(async bytes =>
    WebAssembly.compile(await inflateExact(bytes, launch.translator.bytes, signal)));
  const maker = exact(launch.maker).then(async bytes => ({bytes, ...await compilePublished(bytes, shared)}));
  const image = launch.first && loadPublishedImage(launch.first.wasm, shared, base, cache, signal, get, exact);
  const jobs = [index, support, maker, image] as const;
  try {
    const [checked, translator, maker, image] = await Promise.all(jobs);
    signal.throwIfAborted();
    if (!!checked.initial !== !!image) throw new Error('Published activation has no matching initial image');
    return {generation: launch.release.index.sha256, base, shared, ...checked, translator, maker, image};
  } catch (error) {
    stop.abort(error);
    await Promise.allSettled(jobs);
    throw error;
  }
}
