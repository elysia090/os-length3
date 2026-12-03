// Run the published code for a local release, with filesystem rather than HTTP transport.
import {readFileSync} from 'node:fs';
import {open} from 'node:fs/promises';
import {join, resolve, sep} from 'node:path';
import {Readable} from 'node:stream';
import {fileURLToPath, pathToFileURL} from 'node:url';
import type {openDistribution} from '../deployment/local.ts';
import {webExecutableSources} from '../format/executable-source.ts';
import {blobAsset} from '../format/manifest.ts';
import {digest} from '../host/node/hash.ts';
import {compilePublished, deployedCode} from '../runtime/deployed-code.ts';
import {prepareTree} from '../runtime/prepared-tree.ts';
import {observePublished} from './published-observation.ts';

export async function localPublished(w: ReturnType<typeof openDistribution>, shared: boolean, ready: () => void, report = false) {
  const maker = w.index.execution?.maker;
  if (!maker) throw new Error('Expected a published execution inventory');
  const sidecar = blobAsset(JSON.parse(readFileSync(join(w.dir, 'muk.json'), 'utf8')));
  if (sidecar.path !== maker.path || sidecar.size !== maker.size) throw new Error('The box maker disagrees with its published Wasm descriptor');
  const observation = report ? observePublished(w.about.index.sha256) : null;
  const key = 'maker:' + maker.sha256;
  observation?.select(key, 'maker', maker.sha256);
  const muk = w.stored(maker);
  const programs = webExecutableSources(w.index);
  const {vfs, sources} = prepareTree({muk, makerOrigin: key, captureSources: [...programs.values()].map(value => value.source),
    root: {index: w.index, reading: {
      range: (pack, at, len) => w.readRange(pack, at, len, new Uint8Array(len)),
      decode: (bytes, size) => w.unzstd(bytes, size),
      sha256: digest,
    }},
  });
  const {module, segments} = await compilePublished(muk, shared);
  observation?.verified(key, module);
  const base = pathToFileURL(resolve(w.dir) + sep).href;
  const get: typeof fetch = async (input, init) => {
    const url = new URL(typeof input === 'string' || input instanceof URL ? input : input.url);
    if (!url.href.startsWith(base) || !/^blobs\/[a-f0-9]{64}\.bin$/.test(url.href.slice(base.length))) {
      throw new Error('Invalid local published asset path');
    }
    const handle = await open(fileURLToPath(url), 'r').catch((error: NodeJS.ErrnoException) => {
      if (error.code === 'ENOENT') return null;
      throw error;
    });
    if (!handle) return new Response(null, {status: 404});
    try {
      const info = await handle.stat();
      if (!info.isFile()) throw new Error('Expected a regular published asset');
      init?.signal?.throwIfAborted();
      const file = handle.createReadStream({signal: init?.signal ?? undefined});
      return new Response(Readable.toWeb(file) as ReadableStream<Uint8Array<ArrayBuffer>>);
    } catch (error) {
      await handle.close();
      throw error;
    }
  };
  const reader = deployedCode(programs, base, shared, ready, () => ({release() {}}), get);
  const published = observation ? {...reader, take(origin: string) {
    const descriptor = programs.get(origin);
    if (descriptor) observation.select(origin, 'program', descriptor.program.wasm.sha256);
    const result = reader.take(origin);
    if (result) observation.verified(origin, result.module);
    return result;
  }} : reader;
  const source = sources.get(key)!;
  return {vfs, published, observation, privateTmpMaker: source, publishedSources: [...programs.values()].map(program => program.source),
    executables: [{key, source, module, segments, shared}]};
}
