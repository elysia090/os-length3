import assert from 'node:assert/strict';
import {existsSync, readFileSync} from 'node:fs';
import {test} from 'node:test';
import {commit, importPristineVolume, type Entry, type Layout} from './indexeddb.ts';
import {carryLegacyVolume} from './legacy-carry.ts';
import {Core} from './abi.ts';
import {MemoryFS, WASI, type Entry as CoreEntry} from './wasi.ts';
import {coreWasmPath} from '../build/core-wasm.ts';

const layout: Layout = {nodes: 'nodes', data: 'data', meta: 'meta', generation: 'generation'};
const path = '/data/repos/view/item', encode = (text: string) => new TextEncoder().encode(text);
const body = (text = 'OLD', at = path) => ({path: at, data: encode(text)});
const node = {kind: 'file', path, size: 3, ctime: 91n};
const file = (content = 'OWN'): Entry => ({...node, data: encode(content)});
type Store = Map<IDBValidKey, unknown>;
type RequestEvent = (() => void) | null | undefined;

/** Deterministic transaction boundary: each scope sees its own view; only completion publishes writes. */
class Volume {
  readonly stores = new Map<string, Store>([layout.nodes, layout.data, layout.meta].map(name => [name, new Map()]));
  readonly writes: string[][] = [];
  readonly requests: string[] = [];
  readonly name: string;
  version: number;
  constructor(name = 'why-core', version = 2) { this.name = name; this.version = version; }
  failWrite = false;
  closed = 0;
  beforeRead?: (store: string) => void | Promise<void>;
  private turn = Promise.resolve();
  get generation() { return this.get(layout.meta, layout.generation); }
  get text() { return new TextDecoder().decode((this.get(layout.data, path) as ReturnType<typeof body> | undefined)?.data); }
  get(store: string, key: IDBValidKey) { return this.stores.get(store)!.get(key); }
  put(store: string, key: IDBValidKey, value: unknown) { this.stores.get(store)!.set(key, value); }
  get db(): IDBDatabase {
    const self = this;
    return {name: self.name, get version() { return self.version; },
      objectStoreNames: {length: self.stores.size, contains: (name: string) => self.stores.has(name)},
      transaction: (scope: string | string[], mode?: string, options?: IDBTransactionOptions) =>
        self.transaction(typeof scope === 'string' ? [scope] : scope, mode, options),
      close: () => { self.closed++; }} as unknown as IDBDatabase;
  }

  private transaction(scope: string[], mode = 'readonly', options?: IDBTransactionOptions) {
    const writing = mode === 'readwrite';
    if (writing) assert.equal(options?.durability, 'strict');
    const fail = writing && this.failWrite;
    if (fail) this.failWrite = false;
    const previous = this.turn, ended = Promise.withResolvers<void>();
    this.turn = ended.promise;
    let inflight = 0, mutations = 0, closed = false, aborted = false;
    const view = new Map<string, Store>();
    const ready = previous.then(() => {
      for (const name of scope) view.set(name, structuredClone(this.stores.get(name)!));
    });
    function request<T>(read: () => T, gate?: () => Promise<void> | void) {
      assert.equal(closed, false, 'a finished transaction is inactive');
      const r: {result?: T; error?: unknown; onsuccess?: RequestEvent; onerror?: RequestEvent} = {};
      inflight++;
      void ready.then(async () => {
        await gate?.();
        if (aborted) throw new Error('transaction aborted');
        r.result = structuredClone(read());
        r.onsuccess?.();
      }).catch(error => { r.error = error; r.onerror?.(); }).finally(() => { inflight--; });
      return r;
    }
    const tx = {
      error: undefined as unknown, oncomplete: undefined as RequestEvent, onabort: undefined as RequestEvent,
      abort() { aborted = true; },
      objectStore: (name: string) => {
        assert.ok(scope.includes(name));
        const map = () => view.get(name)!;
        const read = <T>(f: () => T) => {
          this.requests.push(name);
          return request(f, () => this.beforeRead?.(name));
        };
        return {
          keyPath: name === layout.meta ? null : 'path', indexNames: [],
          count: () => read(() => map().size),
          get: (key: IDBValidKey) => read(() => map().get(key)),
          getAllKeys: (_query: undefined, count: number) => {
            assert.equal(count, name === layout.meta ? 2 : 1, 'only read enough keys to check the contract');
            return read(() => [...map().keys()].slice(0, count));
          },
          getAll: (_query: undefined, count: number) => read(() => [...map().values()].slice(0, count)),
          put: (value: {path?: string}, key: IDBValidKey = value.path!) => {
            assert.ok(writing);
            return request(() => { map().set(key, structuredClone(value)); mutations++; });
          },
          delete: (key: IDBValidKey) => {
            assert.ok(writing);
            return request(() => { map().delete(key); mutations++; });
          },
        };
      },
    };
    const finish = () => {
      if (inflight) { setImmediate(finish); return; }
      closed = true;
      if (fail || aborted) {
        tx.error = new DOMException('modeled transaction abort', fail ? 'QuotaExceededError' : 'AbortError');
        tx.onabort?.();
      } else {
        if (writing && mutations) {
          for (const [name, rows] of view) this.stores.set(name, rows);
          this.writes.push(scope);
        }
        tx.oncomplete?.();
      }
      ended.resolve();
    };
    void ready.then(() => setImmediate(finish));
    return tx;
  }
}

function legacy() {
  const v = new Volume('root3-core');
  v.put(layout.nodes, path, node);
  v.put(layout.data, path, body());
  v.put(layout.meta, layout.generation, 71); // This epoch belongs to another volume.
  return v;
}
const adopt = (dest: Volume, old: Volume) => importPristineVolume(dest.db, layout, async () => old.db);

function pauseOnce(v: Volume, store: string) {
  const entered = Promise.withResolvers<void>(), done = Promise.withResolvers<void>();
  v.beforeRead = (name) => {
    if (name !== store) return;
    v.beforeRead = undefined;
    entered.resolve();
    return done.promise;
  };
  return {entered: entered.promise, resume: done.resolve};
}

test('pristine adoption publishes files, metadata and a fresh generation in one transaction', async () => {
  const dest = new Volume(), old = legacy();
  const link = {kind: 'link', path: '/data/link', target: '/data/repos/view/item', mtime: 33n};
  old.put(layout.nodes, link.path, link);
  const empty = {kind: 'file', path: '/data/empty', size: 0};
  old.put(layout.nodes, empty.path, empty);
  old.put(layout.data, empty.path, body('', empty.path));
  assert.deepEqual(await adopt(dest, old), {accounted: false});
  assert.equal(dest.text, 'OLD');
  assert.equal(dest.generation, 1);
  assert.deepEqual(dest.get(layout.nodes, path), node);
  assert.deepEqual(dest.get(layout.nodes, link.path), link);
  assert.deepEqual(dest.get(layout.data, empty.path), body('', empty.path));
  assert.deepEqual(dest.writes, [[layout.nodes, layout.data, layout.meta]]);
  assert.equal(old.closed, 1);
  assert.equal(old.generation, 71);
  assert.equal(old.text, 'OLD');
  assert.equal(await importPristineVolume(dest.db, layout, async () => assert.fail('old source must not open after success')), null);
});

test('an empty legacy volume still records completion without copying its old counter', async () => {
  const dest = new Volume(), old = new Volume();
  old.put(layout.meta, layout.generation, 8);
  assert.deepEqual(await adopt(dest, old), {accounted: false});
  assert.equal(dest.generation, 1);
  assert.equal(dest.stores.get(layout.nodes)!.size, 0);
  assert.equal(await importPristineVolume(dest.db, layout, async () => assert.fail('empty import must not repeat')), null);
});

test('an interrupted transaction leaves no rows or generation, and the retry cannot overwrite an intervening edit', async () => {
  const dest = new Volume(), old = legacy();
  dest.failWrite = true;
  await assert.rejects(adopt(dest, old), {name: 'QuotaExceededError'});
  assert.equal(dest.generation, undefined);
  assert.equal(dest.text, '');
  assert.equal(dest.get(layout.nodes, path), undefined);
  assert.equal(old.text, 'OLD');
  await commit(dest.db, layout, {put: [file()], removed: []}, 0);
  assert.equal(await importPristineVolume(dest.db, layout, async () => assert.fail('retry must not reopen old data')), null);
  assert.equal(dest.text, 'OWN');
  assert.equal(dest.generation, 1);
  assert.deepEqual(dest.writes, [[layout.nodes, layout.data, layout.meta]]);
});

test('independent concurrent openers can adopt exactly once without a Web Lock', async () => {
  const dest = new Volume(), old = legacy(), gate = Promise.withResolvers<void>();
  const bothOpened = Promise.withResolvers<void>();
  let opened = 0;
  const load = () => importPristineVolume(dest.db, layout, async () => {
    if (++opened === 2) bothOpened.resolve();
    await gate.promise;
    return old.db;
  });
  const a = load(), b = load();
  await bothOpened.promise; gate.resolve();
  assert.deepEqual((await Promise.all([a, b])).map(result => !!result).sort(), [false, true]);
  assert.equal(dest.generation, 1);
  assert.equal(dest.text, 'OLD');
  assert.deepEqual(dest.writes, [[layout.nodes, layout.data, layout.meta]]);
  assert.equal(old.closed, 2);
});

test('editing the destination while legacy data is being read wins without any import write', async () => {
  const dest = new Volume(), old = legacy(), pause = pauseOnce(old, layout.data);
  const migrating = adopt(dest, old);
  try {
    await pause.entered;
    await commit(dest.db, layout, {put: [file()], removed: []}, 0);
  } finally { pause.resume(); }
  assert.equal(await migrating, null);
  assert.equal(dest.text, 'OWN');
  assert.equal(dest.generation, 1);
  assert.equal(old.text, 'OLD');
});

test('a committed deletion and a preexisting partial import with no counter are not pristine', async () => {
  const dest = new Volume();
  await commit(dest.db, layout, {put: [file()], removed: []}, 0);
  await commit(dest.db, layout, {put: [], removed: [path]}, 1);
  const fail = async () => assert.fail('not a new destination');
  assert.equal(await importPristineVolume(dest.db, layout, fail), null);
  assert.equal(dest.text, '');
  assert.equal(dest.generation, 2);
  for (const store of [layout.nodes, layout.data]) {
    const partial = new Volume();
    partial.put(store, path, store === layout.nodes ? node : body('NEW'));
    assert.equal(await importPristineVolume(partial.db, layout, fail), null);
    assert.equal(partial.generation, undefined);
  }
});

test('over-budget and mismatched legacy content never begins a destination write', async () => {
  const oversized = legacy(), dest = new Volume();
  oversized.put(layout.nodes, path, {...node, size: (64 << 20) + 1});
  await assert.rejects(adopt(dest, oversized), /too large/);
  assert.deepEqual(oversized.requests, [layout.nodes]);
  assert.equal(dest.generation, undefined);
  const mismatch = legacy();
  mismatch.put(layout.data, path, body('')); // The named node says three bytes.
  await assert.rejects(adopt(dest, mismatch), /do not match/);
  assert.deepEqual(dest.writes, []);
  assert.equal(dest.text, '');
  assert.equal(mismatch.closed, 1);
});

/** Synthetic browser boundary for transfer/retirement. No test reads or deletes a real browser database. */
function browser(source = legacy()) {
  const dest = new Volume(), tables = new Map([[dest.name, dest], [source.name, source]]);
  const trace: string[] = [], active = new Set<string>(), queued = new Map<string, Promise<unknown>>();
  const resume = Promise.withResolvers<void>(), retired = Promise.withResolvers<void>();
  const queuedForLegacy = Promise.withResolvers<void>();
  const policy = {block: '' as '' | 'freeze' | 'delete', failFence: false, failDelete: false};
  function request<T>(run: (r: IDBOpenDBRequest) => Promise<T> | T) {
    const raw = {} as IDBOpenDBRequest;
    void Promise.resolve().then(() => run(raw)).then(value => {
      Object.defineProperty(raw, 'result', {value});
      raw.onsuccess?.(new Event('success'));
    }, error => {
      Object.defineProperty(raw, 'error', {value: error});
      raw.onerror?.(new Event('error'));
    });
    return raw;
  }
  const factory = {
    async databases() { return [...tables.values()].map(({name, version}) => ({name, version})); },
    open(name: string, version?: number) {
      assert.equal(name, source.name);
      return request(async raw => {
        const db = tables.get(name);
        if (version === undefined) {
          trace.push('legacy-open');
          assert.ok(db);
          return db.db;
        }
        assert.equal(version, 3);
        trace.push('freeze-request');
        assert.ok(active.has('why-core:carry') && active.has(source.name));
        assert.equal(dest.generation, 1, 'fence needs a completed destination transaction');
        if (policy.block === 'freeze') {
          raw.onblocked?.({} as IDBVersionChangeEvent);
          await resume.promise;
          assert.ok(active.has(source.name));
        }
        if (policy.failFence) throw new DOMException('modeled source upgrade interrupted', 'AbortError');
        assert.ok(db);
        raw.onupgradeneeded?.({oldVersion: db.version} as IDBVersionChangeEvent);
        db.version = version;
        trace.push('frozen');
        return db.db;
      });
    },
    deleteDatabase(name: string) {
      assert.equal(name, source.name);
      return request(async raw => {
        trace.push('delete-request');
        assert.ok(active.has('why-core:carry') && active.has(source.name));
        assert.equal(tables.get(name)?.version, 3, 'an unresolved deletion must not leave a v2 writer able to reopen');
        assert.equal(dest.generation, 1);
        if (policy.block === 'delete') {
          raw.onblocked?.({} as IDBVersionChangeEvent);
          await resume.promise;
          assert.ok(active.has(source.name));
        }
        if (policy.failDelete) throw new DOMException('modeled source removal interrupted', 'AbortError');
        tables.delete(name);
        trace.push('deleted');
        retired.resolve();
      });
    },
  };
  const locks = {request<T>(name: string, work: () => Promise<T>) {
    if (name === source.name && active.has('why-core:carry')) queuedForLegacy.resolve();
    const previous = queued.get(name) ?? Promise.resolve();
    const job = previous.then(async () => {
      assert.ok(!active.has(name));
      active.add(name);
      try { return await work(); } finally { active.delete(name); }
    });
    queued.set(name, job.catch(() => {}));
    return job;
  }} as unknown as LockManager;
  const run = (custody = true) => carryLegacyVolume(dest.db, layout, factory, custody ? locks : undefined, () => {
    assert.equal(dest.generation, 1, 'publish only a committed adoption');
    trace.push('changed');
  }, (message) => trace.push(message.includes('still open') ? 'blocked' : 'retained'));
  return {dest, tables, source, trace, active, policy, resume, retired, run, locks, queuedForLegacy: queuedForLegacy.promise};
}

test('a fully accounted v2 volume restores all lived-in records before its old name goes away', async () => {
  const b = browser();
  const empty = {kind: 'file', path: '/data/empty', size: 0, ctime: 19n};
  const link = {kind: 'link', path: '/data/link', target: path, ctime: 33n};
  b.source.put(layout.nodes, empty.path, empty);
  b.source.put(layout.data, empty.path, body('', empty.path));
  b.source.put(layout.nodes, link.path, link);
  await b.run();
  assert.deepEqual(b.trace, ['legacy-open', 'changed', 'freeze-request', 'frozen', 'delete-request', 'deleted']);
  assert.deepEqual([...b.tables.keys()], ['why-core']);
  assert.deepEqual(b.dest.stores.get(layout.nodes), b.source.stores.get(layout.nodes));
  assert.deepEqual(b.dest.stores.get(layout.data), b.source.stores.get(layout.data));
  assert.deepEqual(b.dest.writes, [[layout.nodes, layout.data, layout.meta]]);
  assert.equal(b.dest.generation, 1);
});

test('retains usable legacy storage when there is no verified custody or a source row is unaccounted for', async t => {
  const retained = [
    ['no Web Locks', false, (_: Volume) => {}],
    ['orphan body', true, (old: Volume) => old.put(layout.data, '/data/odd', body('KEEP', '/data/odd'))],
    ['another META record', true, (old: Volume) => old.put(layout.meta, 'unknown', {keep: 'ME'})],
    ['unknown store', true, (old: Volume) => old.stores.set('extension', new Map([['value', 'KEEP']]))],
    ['additional body property', true, (old: Volume) => old.put(layout.data, path, {...body(), untouched: 'KEEP'})],
  ] as const;
  for (const [name, custody, seed] of retained) await t.test(name, async () => {
    const b = browser();
    seed(b.source);
    const before = structuredClone(b.source.stores);
    await b.run(custody);
    assert.deepEqual(b.trace, ['legacy-open', 'changed']);
    assert.equal(b.source.version, 2);
    assert.equal(b.tables.get(b.source.name), b.source);
    assert.deepEqual(b.source.stores, before);
    assert.equal(b.dest.text, 'OLD');
  });
});

test('a refused, malformed or over-budget adoption cannot request a source fence or deletion', async t => {
  const cases = [
    ['strict destination abort', /modeled transaction abort/, (b: ReturnType<typeof browser>) => { b.dest.failWrite = true; }],
    ['wrong body length', /do not match/, (b: ReturnType<typeof browser>) => b.source.put(layout.data, path, body('KEEP'))],
    ['over budget', /too large/, (b: ReturnType<typeof browser>) => b.source.put(layout.nodes, path, {...node, size: (64 << 20) + 1})],
  ] as const;
  for (const [name, reason, seed] of cases) await t.test(name, async () => {
    const b = browser();
    seed(b);
    const before = structuredClone(b.source.stores);
    await assert.rejects(b.run(), reason);
    assert.deepEqual(b.trace, ['legacy-open']);
    assert.equal(b.source.version, 2);
    assert.deepEqual(b.source.stores, before);
    assert.equal(b.dest.generation, undefined);
  });
});

test('an interrupted fence leaves the acknowledged source untouched and is never retried from an edited destination', async () => {
  const b = browser();
  b.policy.failFence = true;
  await b.run();
  assert.deepEqual(b.trace, ['legacy-open', 'changed', 'freeze-request', 'retained']);
  assert.equal(b.source.version, 2);
  assert.equal(b.source.text, 'OLD');
  await commit(b.dest.db, layout, {put: [file()], removed: []}, 1);
  b.policy.failFence = false;
  await b.run();
  assert.deepEqual(b.trace, ['legacy-open', 'changed', 'freeze-request', 'retained']);
  assert.equal(b.dest.text, 'OWN');
  assert.equal(b.source.text, 'OLD');
});

test('a blocked close exposes the committed copy but does not release custody or prematurely delete the source', async t => {
  for (const block of ['freeze', 'delete'] as const) await t.test(block, async () => {
    const b = browser();
    b.policy.block = block;
    try {
      await b.run();
      assert.equal(b.dest.text, 'OLD');
      assert.equal(b.tables.get(b.source.name), b.source);
      assert.equal(b.source.version, block === 'freeze' ? 2 : 3);
      assert.deepEqual([...b.active], ['why-core:carry', 'root3-core']);
      assert.equal(b.trace.at(-1), 'blocked');
      assert.equal(b.trace.includes('delete-request'), block === 'delete');
    } finally { b.resume.resolve(); }
    await b.retired.promise;
    assert.deepEqual([...b.tables.keys()], ['why-core']);
  });
});

test('handoff waits for the already-running Root3 writer on its original lock and includes the completed edit', {timeout: 3_000}, async () => {
  const b = browser(), writerEntered = Promise.withResolvers<void>(), finishWrite = Promise.withResolvers<void>();
  const writer = b.locks.request('root3-core', async () => {
    writerEntered.resolve();
    await finishWrite.promise;
    assert.equal(await commit(b.source.db, layout, {put: [file('HOT')], removed: []}, 71), 72);
  });
  await writerEntered.promise;
  const moving = b.run();
  try {
    await b.queuedForLegacy;
    assert.ok(b.active.has('why-core:carry'), 'the new mover has queued behind the old writer');
    assert.deepEqual(b.trace, []);
    assert.equal(b.source.text, 'OLD');
  } finally { finishWrite.resolve(); }
  await Promise.all([writer, moving]);
  assert.equal(b.dest.text, 'HOT');
  assert.deepEqual([...b.tables.keys()], ['why-core']);
});

test('a failed cleanup after the durable writer fence is retained without a second automatic cleanup', async () => {
  const b = browser();
  b.policy.failDelete = true;
  await b.run();
  assert.deepEqual(b.trace, ['legacy-open', 'changed', 'freeze-request', 'frozen', 'delete-request', 'retained']);
  assert.equal(b.source.version, 3);
  assert.equal(b.tables.get(b.source.name), b.source);
  b.policy.failDelete = false;
  await b.run();
  assert.equal(b.trace.length, 6);
  assert.equal(b.dest.text, 'OLD');
  assert.equal(b.source.text, 'OLD');
});

const wasm = coreWasmPath();
test('WASI-created project, README and Home state survive normal v2 retirement', {skip: !existsSync(wasm)}, async () => {
  const image = new WebAssembly.Module(readFileSync(wasm)), env = {WHY_HOME: '/data', WHY_REMOTE: ''};
  const makeCore = (fs: MemoryFS) => Core.start(image, new WASI({fs, env}), () => assert.fail('unexpected network'));
  const original = new MemoryFS(), core = await makeCore(original);
  assert.ok('ok' in core.call('repo_create', {name: 'view', template: 'empty'}));
  assert.ok('ok' in core.call('repo_write', {repo: 'view', path: 'README.md', text: 'Important local notes.'}));
  assert.deepEqual(core.call('state_set', {key: 'profile', json: '{"name":"Grace"}'}), {ok: null});
  const expected = core.call('repo_read', {repo: 'view', path: 'README.md'});
  assert.deepEqual(expected, {ok: {text: 'Important local notes.', size: 22, truncated: false}});
  const source = new Volume('root3-core'), fixture = browser(source);
  assert.equal(await commit(source.db, layout, original.flush(), 0), 1);
  await fixture.run();
  assert.deepEqual([...fixture.tables.keys()], ['why-core']);
  assert.deepEqual(fixture.dest.stores.get(layout.nodes), source.stores.get(layout.nodes));
  assert.deepEqual(fixture.dest.stores.get(layout.data), source.stores.get(layout.data));
  const nodes = [...fixture.dest.stores.get(layout.nodes)!.values()] as CoreEntry[];
  const entries = nodes.map(row => row.kind === 'file' ? {...row, data: (fixture.dest.get(layout.data, row.path) as ReturnType<typeof body>).data} : row);
  const restored = new MemoryFS();
  restored.restore(entries);
  const again = await makeCore(restored);
  assert.deepEqual(again.call('repo_read', {repo: 'view', path: 'README.md'}), expected);
  assert.deepEqual(again.call('state_get', {key: 'profile'}), {ok: '{"name":"Grace"}'});
});

test('two eligible openers do not request a second retirement after the first move completes', async () => {
  const b = browser();
  await Promise.all([b.run(), b.run()]);
  assert.deepEqual(b.trace, ['legacy-open', 'changed', 'freeze-request', 'frozen', 'delete-request', 'deleted']);
  assert.deepEqual([...b.tables.keys()], ['why-core']);
  assert.deepEqual(b.dest.writes, [[layout.nodes, layout.data, layout.meta]]);
});

test('unsupported historical or already-fenced source versions are not opened or removed', async () => {
  for (const version of [1, 3, 4]) {
    const source = legacy();
    source.version = version;
    const b = browser(source);
    await b.run();
    assert.deepEqual(b.trace, []);
    assert.equal(b.dest.generation, undefined);
    assert.equal(b.tables.get(source.name), source);
    assert.equal(b.source.text, 'OLD');
  }
});
