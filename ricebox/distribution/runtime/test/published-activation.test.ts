import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test, type TestContext} from 'node:test';
import {gzipSync} from 'node:zlib';
import type {PublishedActivation, Launch} from '../../format/activation.ts';
import {loadPublishedActivation} from '../published-activation.ts';
import {Fatal} from '../download.ts';
import {authenticatePublishedSeed, publishedSeedBytes} from '../published-seed.ts';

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

function useShelf(t: TestContext, shelf: Pick<Cache, 'match' | 'delete' | 'keys' | 'put'>): void {
  const env = {caches: {async open() { return shelf; }}, location: {href: base}, navigator: {}};
  for (const [key, value] of Object.entries(env)) {
    const before = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, {configurable: true, value});
    t.after(() => {
      if (before) Object.defineProperty(globalThis, key, before);
      else Reflect.deleteProperty(globalThis, key);
    });
  }
}

for (const callerFirst of [false, true]) {
  test(callerFirst ? 'caller retirement wins before terminal headers and still drains the body'
    : 'a terminal network response stops sibling bodies before its own cleanup settles', {timeout: 5000}, async t => {
    const {activation, bodies, launch} = fixture(), end = new AbortController();
    const letHeaders = Promise.withResolvers<void>(), letClose = Promise.withResolvers<void>();
    const entered = Promise.withResolvers<void>(), siblingsClosed = Promise.withResolvers<void>();
    const terminalClose = Promise.withResolvers<unknown>(), seen: string[] = [], siblingReasons: unknown[] = [];
    let pulling = 0, terminalReads = 0, terminalCancels = 0, settled = false, puts = 0;
    useShelf(t, {
      async match() { return undefined; }, async keys() { return []; },
      async delete() { return false; }, async put() { puts++; },
    });
    const running = loadPublishedActivation(activation, base, false, end.signal, async url => {
      const path = String(url).slice(base.length);
      assert.ok(bodies.has(path));
      seen.push(path);
      if (path === launch.root.maker.path) {
        await letHeaders.promise;
        return new Response(new ReadableStream({
          pull() { terminalReads++; },
          cancel(reason) { terminalCancels++; terminalClose.resolve(reason); return letClose.promise; },
        }, {highWaterMark: 0}), {status: 404});
      }
      const wait = Promise.withResolvers<void>();
      return new Response(new ReadableStream({
        pull() { if (++pulling === bodies.size - 1) entered.resolve(); return wait.promise; },
        cancel(reason) {
          siblingReasons.push(reason);
          wait.resolve();
          if (siblingReasons.length === bodies.size - 1) siblingsClosed.resolve();
        },
      }, {highWaterMark: 0}));
    });
    void running.then(() => { settled = true; }, () => { settled = true; });
    const retired = new Error('caller retired this activation'), later = new Error('retirement after the fatal status');
    let cause: unknown;
    t.after(() => { end.abort(retired); letHeaders.resolve(); letClose.resolve(); });
    try {
      await entered.promise;
      if (callerFirst) end.abort(retired);
      letHeaders.resolve();
      cause = await terminalClose.promise;
      await siblingsClosed.promise;
      if (callerFirst) assert.equal(cause, retired);
      else {
        assert.ok(cause instanceof Fatal);
        assert.equal(cause.message, base + launch.root.maker.path + ': 404');
        end.abort(later);
      }
      assert.deepEqual(siblingReasons, [cause, cause]);
      assert.equal(settled, false, 'all admitted body cleanup is part of activation');
      assert.deepEqual([terminalReads, terminalCancels, puts], [0, 1, 0]);
      assert.deepEqual(seen.sort(), [...bodies.keys()].sort());
    } finally { letHeaders.resolve(); letClose.resolve(); }
    await assert.rejects(running, error => error === cause);
    assert.equal(puts, 0);
  });
}

test('a rejected cached body and a retriable network body do not stop a healthy activation', {timeout: 5000}, async t => {
  const {activation, bodies, launch} = fixture(), maker = launch.root.maker.path;
  const closed: number[] = [], deleted: string[] = [], written = new Set<string>();
  const persisted = Promise.withResolvers<void>();
  const failed = (status: number) => new Response(new ReadableStream({
    cancel() { closed.push(status); },
  }, {highWaterMark: 0}), {status});
  useShelf(t, {
    async match(request) { return request === base + maker ? failed(404) : undefined; },
    async keys() { return []; },
    async delete(request) { deleted.push(String(request)); return true; },
    async put(request, response) {
      assert.deepEqual(new Uint8Array(await response.arrayBuffer()), bodies.get(String(request).slice(base.length)));
      written.add(String(request));
      if (written.size === bodies.size) persisted.resolve();
    },
  });
  const counts = new Map<string, number>(), owner = new AbortController();
  const ready = await loadPublishedActivation(activation, base, false, owner.signal, async url => {
    const path = String(url).slice(base.length), requests = (counts.get(path) ?? 0) + 1;
    counts.set(path, requests);
    if (path === maker && requests === 1) return failed(503);
    return new Response(new Uint8Array(bodies.get(path)!));
  });
  assert.deepEqual(ready.maker.bytes, wasm);
  assert.ok(ready.image?.module instanceof WebAssembly.Module);
  assert.deepEqual(closed, [404, 503]);
  assert.deepEqual(deleted, [base + maker]);
  assert.deepEqual([...counts].sort(), [...bodies.keys()].map(k => [k, k === maker ? 2 : 1]).sort());
  await persisted.promise;
});

function signed(launch: Launch): PublishedActivation {
  return {version: 2, sha256: digest(encode(launch)), body: JSON.stringify(launch)};
}

test('the signed launch snapshot and its checked seed survive changes to borrowed envelope properties', async t => {
  const {bodies, launch} = fixture();
  const page = encode({v: 1, rows: []}), sha256 = digest(page);
  const signedLaunch = signed({...launch, seed: {[sha256]: new TextDecoder().decode(page)}});
  const original = crypto.subtle.digest.bind(crypto.subtle);
  const hashing = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  let first = true;
  t.mock.method(crypto.subtle, 'digest', async (algorithm: AlgorithmIdentifier, data: BufferSource) => {
    const work = original(algorithm, data);
    if (first) {
      first = false;
      hashing.resolve();
      await release.promise;
    }
    return work;
  });
  const owner = new AbortController().signal;
  const running = loadPublishedActivation(signedLaunch, base, false, owner, get(bodies));
  await hashing.promise;
  signedLaunch.body = '{}'; signedLaunch.sha256 = '1'.repeat(64);
  release.resolve();
  const result = await running;
  assert.equal(result.launch.program, launch.program);
  assert.deepEqual(publishedSeedBytes(result.seed, owner, {sha256, size: page.byteLength}), page);
});

test('retirement while a bootstrap hash is pending drains the hash without publishing it to a replacement', async t => {
  const {bodies, launch} = fixture();
  const page = encode({v: 1, rows: []}), sha256 = digest(page);
  const activation = signed({...launch, seed: {[sha256]: new TextDecoder().decode(page)}});
  const original = crypto.subtle.digest.bind(crypto.subtle);
  const hashing = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  let pause = true;
  t.mock.method(crypto.subtle, 'digest', async (algorithm: AlgorithmIdentifier, data: BufferSource) => {
    const bytes = ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
    const work = original(algorithm, data);
    if (pause && Buffer.from(bytes).equals(page)) {
      pause = false;
      hashing.resolve();
      await release.promise;
    }
    return work;
  });
  const retiring = new AbortController(), replacement = new AbortController();
  let settled = false;
  const running = loadPublishedActivation(activation, base, false, retiring.signal, get(bodies));
  void running.then(() => { settled = true; }, () => { settled = true; });
  await hashing.promise;
  const gone = new Error('retired during seed verification');
  retiring.abort(gone);
  try {
    const next = await loadPublishedActivation(activation, base, false, replacement.signal, get(bodies));
    assert.equal(settled, false);
    assert.deepEqual(publishedSeedBytes(next.seed, replacement.signal, {sha256, size: page.byteLength}), page);
    assert.throws(() => publishedSeedBytes(next.seed, retiring.signal, {sha256, size: page.byteLength}), {message: gone.message});
  } finally { release.resolve(); }
  await assert.rejects(running, error => error === gone);
});

test('seed hash fanout is bounded and retirement drains only the admitted jobs', async t => {
  const encoder = new TextEncoder();
  const input = Object.fromEntries(Array.from({length: 12}, (_, i) => {
    const value = 'ordinary bootstrap page ' + i;
    return [digest(encoder.encode(value)), value];
  }));
  const original = crypto.subtle.digest.bind(crypto.subtle);
  const full = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  let started = 0, active = 0, settled = false;
  t.mock.method(crypto.subtle, 'digest', async (algorithm: AlgorithmIdentifier, data: BufferSource) => {
    const work = original(algorithm, data);
    if (++started === 4) full.resolve();
    active++;
    try {
      const [result] = await Promise.all([work, release.promise]);
      return result;
    } finally { active--; }
  });
  const owner = new AbortController(), gone = new Error('seed owner retired');
  const running = authenticatePublishedSeed(input, owner.signal);
  void running.then(() => { settled = true; }, () => { settled = true; });
  try {
    await full.promise;
    assert.deepEqual([started, active], [4, 4]);
    owner.abort(gone);
    await new Promise<void>(resolve => setImmediate(resolve));
    assert.equal(settled, false);
  } finally { release.resolve(); }
  await assert.rejects(running, error => error === gone);
  assert.deepEqual([started, active], [4, 0]);
});
