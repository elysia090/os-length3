import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {gzipSync} from 'node:zlib';
import {publishedActivation, type PublishedActivation} from '../../format/activation.ts';
import type {About, Index} from '../../format/manifest.ts';
import {loadPublishedActivation} from '../published-activation.ts';

const base = 'https://staged.example/ricebox/';
const digest = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');
const wasm = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
const encode = (v: unknown) => new TextEncoder().encode(JSON.stringify(v));
const blob = (bytes: Uint8Array) => ({path: 'blobs/' + digest(bytes) + '.bin', sha256: digest(bytes), size: bytes.length});

function fixture() {
  const stored = new Uint8Array(gzipSync(wasm)), code = new Uint8Array(gzipSync(wasm, {level: 1}));
  assert.notEqual(digest(stored), digest(code));
  const maker = blob(wasm), translator = {...blob(stored), bytes: wasm.length, name: 'sods', version: '1', wasm: digest(wasm)};
  const sha = 'f'.repeat(64), name = 'demo', version = '1.2.3', program = '/bin/app';
  const index: Index = {name, version, sha256: sha, codec: 'zstd', translator, translations: [],
    dirs: [], links: [], packs: [{name: sha + '.pack', owner: 'root', bytes: 128}],
    files: [{path: program, size: 12, mode: 0o755, pack: 0, at: 32, len: 12, raw: true}],
    execution: {maker, programs: [{path: program, sha256: sha, wasm: {...blob(code), bytes: wasm.length},
      association: {origin: sha + '_32_12', version: 1, mode: 'whole', sourceSha256: sha, sourceBytes: 12}}]}};
  const bytes = encode(index), indexAsset = {path: 'index-' + digest(bytes) + '.json', sha256: digest(bytes), size: bytes.length};
  const about: About = {name, version, index: indexAsset, sha256: sha, bytes: 99, root: {name, profile: ''}, file: 'archive',
    translator: {name: 'sods', version: '1'}};
  const activation = publishedActivation(about, index, program);
  return {activation, bodies: new Map([[indexAsset.path, bytes], [maker.path, wasm],
    [translator.path, stored], [activation.first!.wasm.path, code]])};
}

function get(loaded: Map<string, Uint8Array>, seen: string[] = []) {
  return async (url: string | URL | Request) => {
    const path = String(url).slice(base.length);
    seen.push(path);
    const bytes = loaded.get(path);
    return bytes ? new Response(new Uint8Array(bytes)) : new Response(null, {status: 404});
  };
}

test('the owner starts all four indispensable acquisitions together and admits only the bound generation', async () => {
  const {activation, bodies} = fixture();
  const seen: string[] = [], entered = Promise.withResolvers<void>(), proceed = Promise.withResolvers<void>();
  const response = get(bodies);
  const running = loadPublishedActivation(activation, base, false, new AbortController().signal, async url => {
    seen.push(String(url));
    if (seen.length === bodies.size) entered.resolve();
    await proceed.promise;
    return response(url);
  });
  const reached = await Promise.race([entered.promise.then(() => true), new Promise<boolean>(resolve => setTimeout(() => resolve(false), 250))]);
  proceed.resolve();
  const prepared = await running;
  assert.ok(reached, 'an index or sidecar round trip gated another authenticated acquisition');
  assert.deepEqual(seen.sort(), [...bodies.keys()].map(path => new URL(path, base).href).sort());
  assert.equal(prepared.generation, activation.release.index.sha256);
  assert.equal(prepared.initial?.source.path, activation.program);
  assert.ok(prepared.image && prepared.image.module instanceof WebAssembly.Module);
  assert.deepEqual(prepared.maker.bytes, wasm);
});

test('published activation is fail-closed on absent metadata, old format and alternate generation or initial image', async () => {
  const {activation, bodies} = fixture();
  const seen: string[] = [], response = get(bodies, seen);
  const signal = new AbortController().signal;
  for (const invalid of [undefined, {version: 0}, {...activation, first: undefined}]) {
    await assert.rejects(loadPublishedActivation(invalid, base, false, signal, response), /Invalid published activation/);
  }
  assert.deepEqual(seen, []);
  const wrong: [PublishedActivation, RegExp][] = [
    [{...activation, release: {...activation.release, version: '9.0.0'}}, /distribution and index disagree/],
    [{...activation, first: null}, /first executable does not match/],
    [{...activation, first: {...activation.first!, wasm: {...activation.first!.wasm, ...activation.translator}}}, /first executable does not match/],
  ];
  for (const [header, message] of wrong) {
    await assert.rejects(loadPublishedActivation(header, base, false, signal, response), message);
  }
  assert.ok(!seen.some(path => /webroot\.json|muk\.json|\.elf$/.test(path)));
  const missing = new Map(bodies); missing.delete(activation.release.index.path);
  await assert.rejects(loadPublishedActivation(activation, base, false, signal, get(missing)), /404/);
});

test('retirement closes every admitted body before the owner returns any preparation', async () => {
  const {activation, bodies} = fixture(), end = new AbortController(), entered = Promise.withResolvers<void>();
  let started = 0, aborted = 0;
  const running = loadPublishedActivation(activation, base, false, end.signal, async (_url, init) => {
    if (++started === bodies.size) entered.resolve();
    const signal = init!.signal!;
    return new Promise<Response>((_resolve, reject) => {
      signal.addEventListener('abort', () => { aborted++; reject(signal.reason); }, {once: true});
    });
  });
  await entered.promise;
  end.abort(new Error('owner retired'));
  await assert.rejects(running, /owner retired/);
  assert.equal(aborted, bodies.size);
});
