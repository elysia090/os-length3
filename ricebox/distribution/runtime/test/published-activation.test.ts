import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {gzipSync} from 'node:zlib';
import type {PublishedActivation, Launch} from '../../format/activation.ts';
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
  const root: Launch['root'] = {v: 1, generation: sha, release: {name, version, sha256: sha, bytes: 99, file: 'archive', root: {name, profile: ''}},
    translator, maker, tree: {kind: 'd', name: '/', page: null, count: 0, nlink: 2, mode: 0o755}, fingerprints: null};
  const first: Launch['first'] = {path: program, sha256: sha, wasm: {...blob(code), bytes: wasm.length},
    association: {origin: sha + '_32_12', version: 1, mode: 'whole', sourceSha256: sha, sourceBytes: 12}};
  const launch: Launch = {root, program, first, seed: {}};
  const activation: PublishedActivation = {version: 2, sha256: digest(encode(launch)), body: JSON.stringify(launch)};
  return {activation, launch, bodies: new Map([[maker.path, wasm], [translator.path, stored], [first.wasm.path, code]])};
}

function get(loaded: Map<string, Uint8Array>, seen: string[] = []) {
  return async (url: string | URL | Request) => {
    const path = String(url).slice(base.length);
    seen.push(path);
    const bytes = loaded.get(path);
    return bytes ? new Response(new Uint8Array(bytes)) : new Response(null, {status: 404});
  };
}

test('the owner starts the three indispensable image/support acquisitions together and admits only the bound generation', async () => {
  const {activation, bodies, launch} = fixture();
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
  assert.equal(prepared.generation, launch.root.generation);
  assert.equal(prepared.launch.first?.path, launch.program);
  assert.ok(prepared.image && prepared.image.module instanceof WebAssembly.Module);
  assert.deepEqual(prepared.maker.bytes, wasm);
});

test('published activation is fail-closed before networking on old shape, bad pin or wrong entry metadata', async () => {
  const {activation, bodies, launch} = fixture();
  const seen: string[] = [], response = get(bodies, seen);
  const signal = new AbortController().signal;
  for (const invalid of [undefined, {version: 0}, {...activation, version: 1}, {...activation, body: undefined}]) {
    await assert.rejects(loadPublishedActivation(invalid, base, false, signal, response), /Invalid published activation/);
  }
  await assert.rejects(loadPublishedActivation({...activation, body: activation.body + ' '}, base, false, signal, response), /bootstrap digest/);
  const wrong = {...launch, program: '/other'};
  await assert.rejects(loadPublishedActivation({...activation, body: JSON.stringify(wrong), sha256: digest(encode(wrong))},
    base, false, signal, response), /different executable/);
  assert.deepEqual(seen, []);
  const missing = new Map(bodies); missing.delete(launch.root.maker.path);
  await assert.rejects(loadPublishedActivation(activation, base, false, signal, get(missing, seen)), /404/);
  assert.ok(!seen.some(path => /webroot\.json|muk\.json|index-|\.elf$/.test(path)));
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
