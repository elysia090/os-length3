import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';
import {useCore} from '../api/host.ts';
import type {Ask} from '../api/client.ts';
import type {Key} from './state.ts';

let instance = 0;
async function page(t: TestContext, shelf: Map<string, string>, ask: Ask) {
  const prior = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  Object.defineProperty(globalThis, 'localStorage', {configurable: true, value: {
    getItem: (k: string) => shelf.get(k) ?? null, removeItem: (k: string) => shelf.delete(k),
    setItem: (k: string, v: string) => shelf.set(k, v),
  }});
  t.after(() => { if (prior) Object.defineProperty(globalThis, 'localStorage', prior); else Reflect.deleteProperty(globalThis, 'localStorage'); });
  useCore(ask);
  // A reload needs fresh state, but its imports must keep this suite's injected core.
  const url = new URL('./state.ts', import.meta.url);
  url.search = new URL(import.meta.url).search;
  url.searchParams.set('instance', String(++instance));
  return await import(url.href) as typeof import('./state.ts');
}

for (const source of ['why.os.todo', 'why.os.unkept.todo']) {
  test(`Home retains ${source} while storage refuses the write; only a durable acknowledgement releases it`, async t => {
    const old = '[{"title":"unsent"}]', shelf = new Map([[source, old]]);
    let stored: string | null = null, writable = false;
    const ask: Ask = async (name, {json}) => {
      if (name === 'state_get') return {ok: stored};
      assert.equal(name, 'state_set');
      if (!writable) return {error: 'refused'};
      stored = String(json);
      return {ok: source.includes('unkept') ? null : stored};
    };
    const first = await page(t, shelf, ask);
    await first.loadState(['todo']);
    assert.equal(first.getState('todo'), old);
    assert.equal(first.unreadable().get('todo'), 'refused');
    assert.equal(shelf.get(source), old);
    const fresh = await page(t, shelf, ask);
    await fresh.loadState(['todo']);
    assert.equal(fresh.getState('todo'), old);
    writable = true;
    await fresh.loadState(['todo']);
    assert.equal(stored, old);
    assert.equal(shelf.has(source), false);
    assert.equal(fresh.unreadable().size, 0);
  });
}

test('Home uses the canonical winner of a conditional import and preserves a changing source', async t => {
  const old = '[]', changed = '[1]', latest = '[2]', shelf = new Map([['why.os.todo', old], ['why.os.band', old]]);
  const p = await page(t, shelf, async (name, {key, json, ifAbsent}) => {
    if (name === 'state_get') return {ok: null};
    assert.equal(ifAbsent, true);
    if (key === 'todo') return {ok: latest}; // a newer durable copy won before this command
    shelf.set('why.os.band', changed); // a newer local copy appeared before the reply
    return {ok: json};
  });
  await p.loadState(['todo', 'band']);
  assert.equal(p.getState('todo'), latest);
  assert.deepEqual([...shelf.values()], [old, changed]);
});

test('only migratable settings reach state_set; the page cannot import Remote or dotfile trust', async t => {
  const allowed: Key[] = ['profile', 'todo', 'band', 'sync', 'lang', 'dotfiles', 'network'];
  const keys = [...allowed, 'trusted', 'remote'] as Key[], writes: string[] = [];
  const shelf = new Map(keys.map(key => [key === 'lang' ? 'why.os.lang.setting' : 'why.os.' + key, '{}']));
  const p = await page(t, shelf, async (name, {key, json}) => {
    if (name === 'state_set') { writes.push(String(key)); return {ok: json}; }
    return {ok: null};
  });
  await p.loadState(keys);
  assert.deepEqual(writes, allowed);
  assert.deepEqual([...shelf.keys()], ['why.os.trusted', 'why.os.remote']);
});

test('a refused import preserves but never activates settings or an unreadable draft', async t => {
  const shelf = new Map([['why.os.network', '["test"]'], ['why.os.todo', 'broken JSON']]);
  const p = await page(t, shelf, async name => name === 'state_get' ? {ok: null} : {error: 'unconfirmed'});
  await p.loadState(['network', 'todo']);
  assert.equal(p.getState('network'), null);
  assert.equal(p.getState('todo'), null);
  assert.equal(shelf.size, 2);
  assert.equal(p.unreadable().size, 2);
});

test('a failed conditional migration never becomes an unconditional journal replay', async t => {
  const old = '[1]', other = '[2]', shelf = new Map([['why.os.todo', old]]);
  let stored: string | null = null;
  const imported: boolean[] = [];
  const p = await page(t, shelf, async (name, {json, ifAbsent}) => {
    if (name === 'state_get') return {ok: stored};
    imported.push(ifAbsent === true);
    if (stored === null) return {error:'storage refused'};
    if (!ifAbsent) stored = String(json);
    return {ok:stored};
  });
  await p.loadState(['todo']);
  assert.equal(p.getState('todo'), old);
  assert.equal(p.getKeptState('todo'), undefined);
  stored = other;
  await p.loadState(['todo']);
  assert.equal(p.getKeptState('todo'), other);
  assert.equal(p.getState('todo'), other);
  assert.deepEqual(imported, [true]);
  assert.equal(shelf.get('why.os.todo'), old);
});

test('a delayed reload does not replace or misreport a locally confirmed save', async t => {
  const kept = '[1]', latest = '[2]';
  const delayed = Promise.withResolvers<{ok:string}>();
  const p = await page(t, new Map(), async (name) => name === 'state_get' ? delayed.promise : {ok:null});
  const refreshing = p.reloadState(['todo']);
  await p.setState('todo', latest);
  delayed.resolve({ok:kept});
  await refreshing;
  assert.equal(p.getKeptState('todo'), latest);
  assert.equal(p.getState('todo'), latest);
});

test('a volatile draft never replays over a different journal or a newer kept value', async t => {
  const draft = '[1]', peer = '[2]', journal = 'why.os.unkept.todo';
  const shelf = new Map<string,string>();
  const writes: unknown[] = [];
  let kept: string | null = null;
  const p = await page(t, shelf, async (name, {json}) => {
    if (name === 'state_get') return {ok:kept};
    writes.push(json);
    return {error:'cannot keep the edit'};
  });
  await p.loadState(['todo']);
  await assert.rejects(p.setState('todo',draft),/cannot keep/);
  // The page copy is now owned by another tab. Reload may read the
  // confirmed peer bytes, but must neither replace its copy nor lose ours.
  shelf.set(journal,peer);
  kept = peer;
  await p.reloadState(['todo']);
  assert.equal(p.getKeptState('todo'),peer);
  assert.equal(p.getState('todo'),draft);
  assert.equal(p.stateUnkept('todo'),true);
  assert.equal(shelf.get(journal),peer);
  assert.deepEqual(writes,[draft]);
});
