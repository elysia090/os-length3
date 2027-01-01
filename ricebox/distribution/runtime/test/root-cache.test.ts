import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test, type TestContext} from 'node:test';
import {setImmediate as turn} from 'node:timers/promises';
import {gzipSync} from 'node:zlib';
import {createRoot, type Stage} from '../root.ts';
import {createAssetCache} from '../release/cache.ts';
import {PARTS, warmOf, type MachineAssets, type WarmAssets} from '../../format/machine.ts';
import type {About, Blob, Index} from '../../format/manifest.ts';

const emptyWasm = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
const hash = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const json = (value: unknown) => new TextEncoder().encode(JSON.stringify(value));

function fixture(t: TestContext, base: string) {
  const page = new URL('https://app.example.test/workspace/');
  const url = (name: string | Request) => name instanceof Request ? name.url : new URL(name, page).href;
  const install = (name: string, value: unknown) => {
    const old = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, {value, configurable: true});
    t.after(() => { if (old) Object.defineProperty(globalThis, name, old); else Reflect.deleteProperty(globalThis, name); });
  };
  const entries = new Map<string, Response>(), prefs = new Map<string, string>();
  const cache = {
    async keys() { return [...entries.keys()].map(absolute => new Request(absolute)); },
    async match(name: string | Request) { return entries.get(url(name))?.clone(); },
    async put(name: string | Request, response: Response) { entries.set(url(name), response); },
    async delete(name: string | Request) { return entries.delete(url(name)); },
  };
  install('location', page);
  install('caches', {async open() { return cache; }});
  install('localStorage', {
    getItem(key: string) { return prefs.get(key) ?? null; },
    setItem(key: string, value: string) { prefs.set(key, value); },
  });
  const requests: string[] = [], assets = new Map<string, Uint8Array>();
  const streams = new Map<string, () => ReadableStream<Uint8Array<ArrayBuffer>>>();
  t.mock.method(globalThis, 'fetch', async (input: string) => {
    const path = url(input); requests.push(path);
    const bytes = assets.get(path);
    return new Response(streams.get(path)?.() ?? (bytes && new Uint8Array(bytes)), {status: bytes ? 200 : 404, headers: {'content-type': 'application/json'}});
  });
  const blob = (bytes: Uint8Array): Blob => {
    const stored = new Uint8Array(gzipSync(bytes)), sha256 = hash(stored), path = `blobs/${sha256}.bin`;
    assets.set(url(base + path), stored);
    return {path, sha256, size: stored.length, bytes: bytes.length};
  };
  const machine = Object.fromEntries(PARTS.map(name => [name, blob(name === 'compiler' ? emptyWasm : json(name))])) as unknown as MachineAssets;
  const pack = 'b'.repeat(64);
  const index: Index = {
    name: 'fixture', version: '1', sha256: 'a'.repeat(64), codec: 'zstd',
    packs: [{name: `${pack}.pack`, owner: 'fixture', bytes: 100}], files: [], dirs: [], links: [], machine,
  };
  const publish = (metadata: Partial<About> = {}) => {
    const body = json(index), id = hash(body), path = `index-${id}.json`;
    const about: About = {name: index.name, version: '1', sha256: index.sha256, bytes: 1, file: 'root.tar.zst',
      root: {name: 'fixture', profile: 'fixture'}, index: {path, sha256: id, size: body.length},
      ...metadata};
    assets.set(url(base + 'webroot.json'), json(about));
    assets.set(url(base + path), body);
    return about;
  };
  const root = () => createRoot({base, usedKey: 'used', message: key => key,
    missing: () => 'missing release', errorText: String});
  return {assets, streams, requests, index, pack, entries, prefs, cache, root, publish, url, install, blob, machine};
}

for (const base of ['layers/', 'https://assets.example.test/webroot/']) {
  test(`a root keeps its index and its machine, and lets everything else go, for ${base}`, async t => {
    const f = fixture(t, base), about = f.publish(), root = f.root();
    const compiler = base + f.machine.compiler.path, old = `${base}blobs/${'c'.repeat(64)}.bin`;
    for (const path of [compiler, old]) await f.cache.put(path, new Response(new Uint8Array(f.assets.get(f.url(path)) ?? [1])));
    // Earlier builds wrote pathnames and URLs; the time of a live entry is kept from either.
    f.prefs.set('used', JSON.stringify({[new URL(f.url(old)).pathname]: 11, [f.url(old)]: 22}));
    const loaded = await root.load();
    await turn();
    assert.deepEqual([...f.entries.keys()].sort(),
      [about.index.path, ...PARTS.map(name => f.machine[name].path)].map(path => f.url(base + path)).sort());
    assert.equal(JSON.parse(f.prefs.get('used') ?? '{}')[f.url(old)], undefined);
    assert.ok(loaded.machine.compiler instanceof WebAssembly.Module);
    assert.deepEqual(loaded.machine.start, {kernel: json('kernel'), init: json('init')});
    // Another caller at the same address fetches the release's name and nothing it names.
    f.requests.length = 0;
    await f.root().load();
    assert.deepEqual(f.requests, [f.url(base + 'webroot.json'), f.url(base + 'warm.json')]);
  });
}

test('a root released without a machine runs in the one served beside it', async t => {
  const base = '/layers/', f = fixture(t, base);
  delete f.index.machine;
  f.publish();
  await assert.rejects(f.root().load(), /404/);
  f.assets.set(f.url(base + 'machine.json'), json(f.machine));
  assert.deepEqual((await f.root().load()).machine.muk, json('muk'));
  f.assets.set(f.url(base + 'machine.json'), json({...f.machine, muk: {...f.machine.muk, path: `blobs/${'c'.repeat(64)}.bin`}}));
  await assert.rejects(f.root().load(), /invalid blob descriptor/);
});

test('a page comes back to the machine saved beside its root, and reads no kernel', async t => {
  const base = '/layers/', f = fixture(t, base), state = Uint8Array.of(1, 2, 3), handles: WarmAssets['handles'] = [[1, '/']];
  const warm = {of: warmOf(f.machine), state: f.blob(state), code: f.blob(Uint8Array.of(...emptyWasm, 0, 1, 0)), handles};
  f.publish();
  f.assets.set(f.url(base + 'warm.json'), json(warm));
  // The first visit starts one itself, and has the saved one brought once it is told that nothing waits.
  f.install('navigator', {});
  const first = f.root();
  assert.ok('kernel' in (await first.load()).machine.start);
  const saved = [warm.state, warm.code].map(({path}) => f.url(base + path));
  assert.ok(saved.every(url => !f.requests.includes(url)));
  first.keepSaved();
  await turn(), await turn();
  first.keepSaved();
  assert.deepEqual(f.requests.filter(url => saved.includes(url)), saved);
  while (!saved.every(url => f.entries.has(url))) await turn();
  f.requests.length = 0;
  const {start} = (await f.root().load()).machine;
  assert.ok('state' in start && start.code instanceof WebAssembly.Module);
  assert.deepEqual([new Uint8Array(await start.state.arrayBuffer()), start.handles], [state, handles]);
  for (const name of ['kernel', 'init'] as const) assert.ok(!f.requests.includes(f.url(base + f.machine[name].path)), name);
  for (const wrong of [{of: ['another', 'kernel', 'init']}, {handles: [['1', '/']]}, {state: {...warm.state, bytes: 2 ** 40}}]) {
    f.assets.set(f.url(base + 'warm.json'), json({...warm, ...wrong}));
    await assert.rejects(f.root().load(), /saved machine|invalid machine/);
  }
});

test('all runtime readers bind an authenticated index to this release', async t => {
  const f = fixture(t, '/layers/');
  f.index.version = 'another version';
  f.publish();
  const root = f.root();
  for (const read of [root.rootIndex, root.load]) {
    await assert.rejects(read(), /distribution and index disagree/);
  }
});

test('overlapping metadata and execution demand read one exact index cold and warm', {timeout: 5000}, async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish();
  const indexURL = f.url(base + about.index.path);
  const body = f.assets.get(indexURL)!;
  const started = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  f.streams.set(indexURL, () => new ReadableStream({
    async start(stream) {
      started.resolve();
      await release.promise;
      stream.enqueue(new Uint8Array(body));
      stream.close();
    },
  }));
  const root = f.root();
  const cold = Promise.all([root.rootIndex(), root.load()]);
  await started.promise;
  await turn(); // The second consumer reaches its read before the first body finishes.
  release.resolve();
  const [metadata, prepared] = await cold;
  assert.deepEqual(metadata, prepared.root.index);
  assert.notEqual(metadata, prepared.root.index, 'each consumer owns its parsed index');
  assert.notEqual(metadata?.files, prepared.root.index.files);
  assert.equal(f.requests.filter(url => url === indexURL).length, 1);
  assert.equal(f.requests.filter(url => url === f.url(base + 'webroot.json')).length, 2, 'not a shared release selection');
  await turn();
  assert.ok(f.entries.has(indexURL));

  const match = t.mock.method(f.cache, 'match');
  f.requests.length = 0;
  const warm = f.root();
  await Promise.all([warm.rootIndex(), warm.load()]);
  assert.ok(!f.requests.includes(indexURL));
  assert.equal(match.mock.calls.filter(({arguments: [name]}) => f.url(name) === indexURL).length, 1);
});

test('sharing verified bytes does not share a release binding', async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish();
  const get = fetch;
  t.mock.method(globalThis, 'fetch', (input: string, init?: RequestInit) =>
    f.url(input) === f.url(base + 'webroot.json') && init?.cache === 'no-cache'
      ? Promise.resolve(Response.json({...about, version: 'another release'})) : get(input, init));
  const root = f.root();
  const [metadata, prepared] = await Promise.allSettled([root.rootIndex(), root.load()]);
  assert.equal(metadata.status, 'rejected');
  assert.match(String(metadata.reason), /distribution and index disagree/);
  assert.equal(prepared.status, 'fulfilled');
  assert.equal(prepared.value.about.version, about.version);
});

test('same-path descriptors with different sizes cannot join the same read', async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish(), at = base + about.index.path;
  // Both assets are already warm: a cold write also inspects the
  // cache's index response header for quota accounting, not an index demand.
  for (const url of [at, ...PARTS.map(name => base + f.machine[name].path)]) {
    await f.cache.put(url, new Response(new Uint8Array(f.assets.get(f.url(url))!)));
  }
  const get = fetch;
  t.mock.method(globalThis, 'fetch', (input: string, init?: RequestInit) =>
    f.url(input) === f.url(base + 'webroot.json') && init?.cache === 'no-cache'
      ? Promise.resolve(Response.json({...about, index: {...about.index, size: about.index.size + 1}})) : get(input, init));
  const root = f.root(), match = t.mock.method(f.cache, 'match');
  const [metadata, prepared] = await Promise.allSettled([root.rootIndex(), root.load()]);
  assert.equal(metadata.status, 'rejected');
  assert.match(String(metadata.reason), /wrong size/);
  assert.equal(prepared.status, 'fulfilled');
  assert.equal(prepared.value.about.index.sha256, about.index.sha256);
  assert.equal(match.mock.calls.filter(({arguments: [name]}) => f.url(name) === f.url(at)).length, 2);
});

test('a shared index failure does not survive a retry in the same loader', {timeout: 5000}, async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish(), indexURL = f.url(base + about.index.path);
  const body = f.assets.get(indexURL)!;
  f.assets.delete(indexURL);
  const started = Promise.withResolvers<void>(), release = Promise.withResolvers<void>(), get = fetch;
  t.mock.method(globalThis, 'fetch', async (input: string, init?: RequestInit) => {
    if (f.url(input) === indexURL) {
      started.resolve();
      await release.promise;
    }
    return get(input, init);
  });
  const root = f.root(), failed = Promise.allSettled([root.rootIndex(), root.load()]);
  await started.promise;
  await turn();
  release.resolve();
  for (const result of await failed) {
    assert.equal(result.status, 'rejected');
    assert.match(String(result.reason), /404/);
  }
  assert.equal(f.requests.filter(url => url === indexURL).length, 1);

  f.assets.set(indexURL, body);
  const [metadata, prepared] = await Promise.all([root.rootIndex(), root.load()]);
  assert.deepEqual(metadata, prepared.root.index);
  assert.equal(f.requests.filter(url => url === indexURL).length, 2);
});

test('a settled index read is not a second asset cache', async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish(), root = f.root();
  await root.rootIndex();
  await turn();
  await f.cache.delete(base + about.index.path);
  await root.load();
  assert.equal(f.requests.filter(url => url === f.url(base + about.index.path)).length, 2);
});

test('the read-only index does not accept a retired file owner', async t => {
  const f = fixture(t, '/layers/');
  Object.assign(f.index, {fileStore: null});
  f.publish();
  await assert.rejects(f.root().rootIndex(), /Unsupported file owner/);
});

test('runtime does not fetch an index from a noncanonical path', async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish();
  const path = 'index.json';
  f.assets.set(f.url(base + path), f.assets.get(f.url(base + about.index.path))!);
  f.publish({index: {...about.index, path}});
  const root = f.root();
  for (const read of [root.rootIndex, root.load]) {
    await assert.rejects(read(), /invalid index descriptor/);
  }
  assert.equal(f.requests.includes(f.url(base + path)), false);
});

test('cached bytes must still match the current release descriptor size', async t => {
  const base = '/layers/', f = fixture(t, base), about = f.publish();
  const bytes = f.assets.get(f.url(base + about.index.path))!;
  await f.cache.put(base + about.index.path, new Response(new Uint8Array(bytes)));
  f.publish({index: {...about.index, size: about.index.size + 1}});
  await assert.rejects(f.root().rootIndex(), /wrong size/);
});

test('quota eviction stops once the oldest asset makes room for a new one', async t => {
  const base = 'https://assets.example.test/webroot/', f = fixture(t, base);
  f.install('navigator', {storage: {async estimate() { return {quota: 400, usage: 390}; }}});
  const storage = createAssetCache({base, usedKey: 'used'});
  const old = base + 'old', recent = base + 'recent', adding = base + 'adding';
  const stored = () => new Response(new Uint8Array(30), {headers: {'content-length': '30'}});
  // Insert out of order: last use, not insertion order, selects the eviction.
  await f.cache.put(recent, stored());
  await f.cache.put(old, stored());
  f.prefs.set('used', JSON.stringify({[old]: 1, [new URL(recent).pathname]: 2}));

  assert.equal(await storage.keep(adding, new Uint8Array(20)), true);
  assert.equal(f.entries.has(old), false);
  assert.equal(f.entries.has(recent), true);
  assert.equal(f.entries.has(adding), true);
});

function quotaFixture(t: TestContext, usage: number) {
  const base = '/layers/', f = fixture(t, base);
  f.install('navigator', {storage: {async estimate() { return {quota: 400, usage}; }}});
  const storage = createAssetCache({base, usedKey: 'used'});
  const seed = (key: string, size: number) => f.cache.put(base + key, new Response(new Uint8Array(size),
    {headers: {'content-length': String(size)}}));
  const keep = (key: string, size: number) => storage.keep(base + key, new Uint8Array(size).fill(42));
  const keys = () => [...f.entries.keys()].map(url => new URL(url).pathname);
  return {f, storage, seed, keep, keys};
}

test('replacing an asset charges only its growth and does not evict its neighbor', async t => {
  const {storage, seed, keep, keys} = quotaFixture(t, 390);
  await seed('asset', 60);
  await seed('neighbor', 30);
  assert.equal(await keep('asset', 65), true); // +5 bytes, with 10 bytes free by both estimates
  assert.deepEqual(keys(), ['/layers/asset', '/layers/neighbor']);
  assert.deepEqual(await storage.keptWebroot(), {bytes: 95, files: 2});
});

test('the cache share alone can require eviction; an oversized write leaves useful entries alone', async t => {
  const {seed, keep, keys} = quotaFixture(t, 100);
  await seed('old', 30);
  await seed('recent', 60);
  assert.equal(await keep('oversized', 101), false);
  assert.deepEqual(keys(), ['/layers/old', '/layers/recent']);
  assert.equal(await keep('new', 30), true);
  assert.deepEqual(keys(), ['/layers/recent', '/layers/new']);
});

test('an origin too full even after evicting this cache does not lose its existing copies', async t => {
  const {seed, keep, keys} = quotaFixture(t, 399);
  await seed('only', 10);
  assert.equal(await keep('new', 20), false);
  assert.deepEqual(keys(), ['/layers/only']);
});

test('a rejected eviction frees no bytes and does not prevent trying the next asset', async t => {
  const {f, storage, seed, keep, keys} = quotaFixture(t, 399);
  for (const key of ['locked', 'old', 'recent']) await seed(key, 30);
  const remove = f.cache.delete.bind(f.cache);
  t.mock.method(f.cache, 'delete', async (name: string | Request) => {
    if (f.url(name) === f.url('/layers/locked')) throw new Error('cache delete failed');
    return remove(name);
  });
  assert.equal(await keep('new', 20), true);
  assert.deepEqual(keys(), ['/layers/locked', '/layers/recent', '/layers/new']);
  await storage.forgetOthers(url => !url.endsWith('/locked'));
  assert.deepEqual(await storage.keptWebroot(), {bytes: 80, files: 3}, 'a failed cleanup is not a deletion');
});

test('a browser refusing an estimated-to-fit replacement retains the old bytes and their charge', async t => {
  const {f, storage, seed, keep, keys} = quotaFixture(t, 390);
  await seed('asset', 60);
  await seed('neighbor', 30);
  const put = t.mock.method(f.cache, 'put', async () => { throw new DOMException('full', 'QuotaExceededError'); });
  assert.equal(await keep('asset', 65), false);
  assert.equal(put.mock.callCount(), 1);
  assert.deepEqual(keys(), ['/layers/asset', '/layers/neighbor']);
  assert.deepEqual(new Uint8Array(await f.entries.get(f.url('/layers/asset'))!.clone().arrayBuffer()), new Uint8Array(60));
  assert.deepEqual(await storage.keptWebroot(), {bytes: 90, files: 2});
});

test('an entry removed by another cache writer cannot be credited toward a replacement', async t => {
  const {f, storage, seed, keep} = quotaFixture(t, 390);
  await seed('asset', 60);
  assert.deepEqual(await storage.keptWebroot(), {bytes: 60, files: 1});
  await f.cache.delete('/layers/asset');
  assert.equal(await keep('asset', 60), false);
  assert.deepEqual(await storage.keptWebroot(), {bytes: 0, files: 0});
});

test('overlapping writes do not both claim the same space in the cache share', async t => {
  const {storage, keep, keys} = quotaFixture(t, 100);
  assert.deepEqual(await Promise.all([keep('first', 60), keep('second', 60)]), [true, true]);
  assert.deepEqual(keys(), ['/layers/second']);
  assert.deepEqual(await storage.keptWebroot(), {bytes: 60, files: 1});
});

test('asset checks copy shared buffers, and a Worker with none left rests until the next', async t => {
  const base = '/layers/', f = fixture(t, base);
  t.mock.timers.enable({apis: ['setTimeout']});
  let made = 0, ended = 0;
  class CheckingWorker extends EventTarget {
    constructor() { super(); made++; }
    terminate() { ended++; }
    postMessage(data: {id: number; bytes: ArrayBuffer}, transfer: ArrayBuffer[]) {
      const received = structuredClone(data, {transfer});
      const bytes = new Uint8Array(received.bytes);
      queueMicrotask(() => this.dispatchEvent(new MessageEvent('message', {
        data: {id: received.id, bytes: received.bytes, sha256: hash(bytes)},
      })));
    }
  }
  f.install('Worker', CheckingWorker);
  const storage = createAssetCache({base, usedKey: 'used'});
  const source = new Uint8Array(new SharedArrayBuffer(4));
  source.set([1, 2, 3, 4]);
  const answer = await storage.checked(source, false, true);
  assert.deepEqual(answer.bytes, source);
  assert.equal(answer.sha256, hash(source));
  assert.equal(source.byteLength, 4);
  assert.ok(answer.bytes.buffer instanceof ArrayBuffer);
  t.mock.timers.tick(499);
  await storage.checked(source, false, true);
  t.mock.timers.tick(499);
  assert.deepEqual([made, ended], [1, 0]);
  t.mock.timers.tick(1);
  assert.deepEqual([made, ended], [1, 1]);
  assert.equal((await storage.checked(source, false, true)).sha256, hash(source));
  assert.equal(made, 2);
});

test('asset operations fall back locally only when a Worker rejected the handoff', async t => {
  const base = '/layers/', f = fixture(t, base);
  class RejectingWorker extends EventTarget {
    postMessage() { throw new Error('handoff rejected'); }
    terminate() {}
  }
  f.install('Worker', RejectingWorker);
  const storage = createAssetCache({base, usedKey: 'used'});
  const source = Uint8Array.of(1, 2, 3), sha256 = hash(source);
  const answer = await storage.checked(source, false, true);
  assert.equal(answer.bytes, source);
  assert.equal(answer.sha256, sha256);
  assert.equal(await storage.keep(base + 'file', source), true);
  assert.deepEqual(new Uint8Array(await (await f.cache.match(base + 'file'))!.arrayBuffer()), source);
});

test('a lost Worker reply fails the lent check without reusing detached bytes', {timeout: 5_000}, async t => {
  const base = '/layers/', f = fixture(t, base);
  let stopped = 0;
  class UnreadableWorker extends EventTarget {
    postMessage(message: unknown, transfer: ArrayBuffer[]) {
      structuredClone(message, {transfer});
      queueMicrotask(() => this.dispatchEvent(new Event('messageerror')));
    }
    terminate() { stopped++; }
  }
  f.install('Worker', UnreadableWorker);
  const storage = createAssetCache({base, usedKey: 'used'});
  const lent = Uint8Array.of(1, 2);
  await assert.rejects(storage.checked(lent, false, true), /could not be checked/);
  assert.equal(lent.byteLength, 0, 'the original buffer belongs to the retired Worker');
  assert.equal(stopped, 1);
  const usable = Uint8Array.of(3, 4);
  assert.deepEqual(await storage.checked(usable, false, false), {bytes: usable, sha256: hash(usable)});
});

test('progress counts what is fetched, a part shared by two names once', async t => {
  const base = '/layers/', f = fixture(t, base), url = f.url(base + f.machine.compiler.path), blob = f.assets.get(url)!;
  f.machine.init = f.machine.muk;
  f.streams.set(url, () => new ReadableStream({start(controller) {
    controller.enqueue(new Uint8Array(blob.subarray(0, 3)));
    controller.enqueue(new Uint8Array(blob.subarray(3)));
    controller.close();
  }}));
  f.publish();
  const root = f.root(), stages: Stage[] = [];
  t.after(root.watchLoad(stage => stages.push(stage)));
  await root.load();
  const {compiler, decoder, kernel, muk} = f.machine, of = compiler.size + decoder.size + kernel.size + muk.size;
  const fetches = stages.filter(stage => stage.at === 'fetch');
  assert.deepEqual(fetches[0], {at: 'fetch', got: 0, of});
  assert.deepEqual(fetches.at(-1), {at: 'fetch', got: of, of});
  assert.equal(stages.at(-1)!.at, 'ready');
});
