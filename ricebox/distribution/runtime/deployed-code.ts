import {readImages} from '../../sods/runtime/linux.ts';
import {prepare} from '../../sods/runtime/translate.ts';
import type {DeployedWasm, ExecutableArtifact} from '../format/manifest.ts';
import {digest} from './download.ts';
import {compileFramedAot, inflateExact} from './framed-aot.ts';
import {createAssetCache} from './asset-cache.ts';
import {shardedAotResponse} from './aot-shards.ts';

export async function compilePublished(wasm: Uint8Array, shared: boolean) {
  const image = prepare(wasm, {shared});
  return {module: await WebAssembly.compile(image.wasm), segments: image.segments, size: image.wasm.byteLength};
}

type ImageCache = Parameters<typeof shardedAotResponse>[2];

export async function loadPublishedImage(asset: DeployedWasm, shared: boolean, base: string,
                                        cache: ImageCache, signal: AbortSignal, get: typeof fetch = fetch,
                                        storedFor?: (asset: DeployedWasm) => Promise<Uint8Array<ArrayBuffer>>) {
  const url = new URL(asset.path, base);
  if ('framing' in asset) return compileFramedAot(asset, shared, async signal => asset.framing?.shards
    ? shardedAotResponse(asset, base, cache, signal, undefined, {fetch: get})
    : get(url, {signal}), signal);
  const stored = storedFor ? await storedFor(asset) : await (async () => {
    const response = await get(url, {signal});
    if (!response.ok) {
      await response.body?.cancel();
      throw new Error('HTTP ' + response.status);
    }
    const bytes = new Uint8Array(await response.arrayBuffer());
    if (bytes.byteLength !== asset.size || await digest(bytes) !== asset.sha256) throw new Error('stored bytes failed verification');
    return bytes;
  })();
  signal.throwIfAborted();
  // Once the stored stream is authenticated there is no independent expanded
  // digest. Limit decompression to the exact stored descriptor's output size.
  const wasm = await inflateExact(stored, asset.bytes, signal);
  const compiled = await compilePublished(wasm, shared);
  signal.throwIfAborted();
  return compiled;
}

/** Load only code that the deployment bound to a canonical inode. Transport supplies bytes, never authority. */
export function deployedCode(programs: ReadonlyMap<string, {program: ExecutableArtifact}>, base: string,
                             shared: boolean, ready: () => void, begin: () => {release(): void}, get: typeof fetch = fetch) {
  const retiring = new AbortController();
  const cache = createAssetCache({base, usedKey: '', checkSignal: retiring.signal, inlineCheck: true});
  const reader = readImages(origin => programs.has(origin), async origin => {
    const {program} = programs.get(origin)!;
    const operation = begin();
    try {
      const signal = AbortSignal.any([retiring.signal, AbortSignal.timeout(60_000)]);
      return await loadPublishedImage(program.wasm, shared, base, cache, signal, get);
    } catch (cause) {
      throw new Error(`ricebox: could not load deployed Wasm for ${program.path}`, {cause});
    } finally { operation.release(); }
  }, ready);
  return {...reader, close() { reader.close(); retiring.abort(); }};
}
