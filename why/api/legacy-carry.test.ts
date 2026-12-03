import assert from 'node:assert/strict';
import {test} from 'node:test';
import {commit, importPristineVolume, type Entry, type Layout} from './indexeddb.ts';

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
  failWrite = false;
  closed = 0;
  beforeRead?: (store: string) => void | Promise<void>;
  private turn = Promise.resolve();
  get generation() { return this.get(layout.meta, layout.generation); }
  get text() { return new TextDecoder().decode((this.get(layout.data, path) as ReturnType<typeof body> | undefined)?.data); }
  get(store: string, key: IDBValidKey) { return this.stores.get(store)!.get(key); }
  put(store: string, key: IDBValidKey, value: unknown) { this.stores.get(store)!.set(key, value); }
  get db(): IDBDatabase { return {transaction: (scope: string[], mode?: string, options?: IDBTransactionOptions) => this.transaction(scope, mode, options),
    close: () => { this.closed++; }} as unknown as IDBDatabase; }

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
          get: (key: IDBValidKey) => read(() => map().get(key)),
          getAllKeys: (_query: undefined, count: number) => {
            assert.equal(count, 1, 'pristine probe needs at most one key per store');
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
  const v = new Volume();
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
  assert.equal(await adopt(dest, old), true);
  assert.equal(dest.text, 'OLD');
  assert.equal(dest.generation, 1);
  assert.deepEqual(dest.get(layout.nodes, path), node);
  assert.deepEqual(dest.get(layout.nodes, link.path), link);
  assert.deepEqual(dest.get(layout.data, empty.path), body('', empty.path));
  assert.deepEqual(dest.writes, [[layout.nodes, layout.data, layout.meta]]);
  assert.equal(old.closed, 1);
  assert.equal(old.generation, 71);
  assert.equal(old.text, 'OLD');
  assert.equal(await importPristineVolume(dest.db, layout, async () => assert.fail('old source must not open after success')), false);
});

test('an empty legacy volume still records completion without copying its old counter', async () => {
  const dest = new Volume(), old = new Volume();
  old.put(layout.meta, layout.generation, 8);
  assert.equal(await adopt(dest, old), true);
  assert.equal(dest.generation, 1);
  assert.equal(dest.stores.get(layout.nodes)!.size, 0);
  assert.equal(await importPristineVolume(dest.db, layout, async () => assert.fail('empty import must not repeat')), false);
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
  assert.equal(await importPristineVolume(dest.db, layout, async () => assert.fail('retry must not reopen old data')), false);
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
  assert.deepEqual((await Promise.all([a, b])).sort(), [false, true]);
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
  assert.equal(await migrating, false);
  assert.equal(dest.text, 'OWN');
  assert.equal(dest.generation, 1);
  assert.equal(old.text, 'OLD');
});

test('a committed deletion and a preexisting partial import with no counter are not pristine', async () => {
  const dest = new Volume();
  await commit(dest.db, layout, {put: [file()], removed: []}, 0);
  await commit(dest.db, layout, {put: [], removed: [path]}, 1);
  const fail = async () => assert.fail('not a new destination');
  assert.equal(await importPristineVolume(dest.db, layout, fail), false);
  assert.equal(dest.text, '');
  assert.equal(dest.generation, 2);
  for (const store of [layout.nodes, layout.data]) {
    const partial = new Volume();
    partial.put(store, path, store === layout.nodes ? node : body('NEW'));
    assert.equal(await importPristineVolume(partial.db, layout, fail), false);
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
