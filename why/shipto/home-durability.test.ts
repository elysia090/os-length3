import assert from 'node:assert/strict';
import {test} from 'node:test';
import type {Ask} from '../api/client.ts';
import {core, useCore} from '../api/host.ts';
import {buildCoreWasm} from '../build/core-wasm.ts';
import {nodeCore} from '../app/testing/node-core.ts';
import {browserOnRemote} from '../app/testing/remote.ts';

const todo = (title: string) => JSON.stringify([{id: 'one', title}]);

test('Home only agrees confirmed edits with the Remote, retaining a refused or delayed draft', async t => {
  const b = await browserOnRemote(), life = await import('./lifecycle.ts');
  const actual = nodeCore(buildCoreWasm({quiet:true}), {WHY_HOME:'/data', WHY_REMOTE:b.URL, WHY_DEVICE:'Node fixture'});
  let write: Ask = actual, agreements = 0;
  useCore((name, args) => {
    if (args.key === 'todo' && name === 'home_sync') agreements++;
    return args.key === 'todo' && name === 'state_set' ? write(name,args) : actual(name,args);
  });
  await b.browserAs(b.token);
  const events = new EventTarget();
  for (const [name, value] of [
    ['addEventListener', events.addEventListener.bind(events)],
    ['document', {addEventListener:events.addEventListener.bind(events), visibilityState:'visible'}],
  ] as const) {
    const was = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, {configurable:true, value});
    t.after(() => { if (was) Object.defineProperty(globalThis, name, was); else Reflect.deleteProperty(globalThis, name); });
  }
  t.after(() => life.end());

  const journal = 'why.os.unkept.todo', durable = () => core<string>('state_get', {key:'todo'});
  const remote = async () => (await b.remoteHome('todo')).value;
  const start = todo('agreed');
  await b.state.setState('todo', start);
  await b.settings.syncHome('todo');
  await life.begin(); // Product listener; the test never calls homeChanged itself.
  await life.settled();
  assert.equal(await remote(), start);
  assert.equal(life.homeUnsent('todo'), false);

  const quiet = async (kept: string, draft: string) => {
    const before = agreements;
    await life.settled(); // visibility/leave flush path
    await life.look(); // periodic/focus comparison must not see a draft as a local change to send
    await life.settled();
    assert.equal(await durable(), kept);
    assert.equal(await remote(), kept);
    assert.equal(b.state.getState('todo'), draft);
    assert.equal(life.homeUnsent('todo'), true);
    assert.equal(agreements, before, 'no agreement is scheduled for a provisional edit');
  };
  const pending = todo('waiting for storage'), gate = Promise.withResolvers<void>();
  write = async (name, args) => { await gate.promise; return actual(name,args); };
  const saving = b.state.setState('todo', pending);
  try {
    assert.equal(localStorage.getItem(journal), pending);
    await quiet(start, pending);
  } finally {
    gate.resolve();
    await saving;
    write = actual;
  }
  await life.settled();
  assert.equal(await remote(), pending);
  assert.equal(localStorage.getItem(journal), null);
  assert.equal(life.homeUnsent('todo'), false);

  let previous = pending;
  for (const journalUsable of [true,false]) {
    const refused = todo(journalUsable ? 'journal holds refused draft' : 'only the open page holds refused draft');
    const set = localStorage.setItem;
    write = async () => ({error:'disk refused this edit'});
    try {
      if (!journalUsable) localStorage.setItem = function (key,value) {
        if (key === journal) throw new Error('page journal refused');
        set.call(this,key,value);
      };
      await assert.rejects(b.state.setState('todo', refused), /disk refused/);
      // An ordinary reload of Home values must not overwrite the only draft.
      await b.state.reloadState(['todo']);
      await quiet(previous, refused);
      assert.equal(localStorage.getItem(journal), journalUsable ? refused : null);
    } finally {
      write = actual;
      localStorage.setItem = set;
    }
    if (journalUsable) await b.state.loadState(['todo']);
    else await b.state.setState('todo', refused); // volatile drafts require an explicit resave
    await life.settled();
    assert.equal(await remote(), refused);
    assert.equal(await durable(), refused);
    assert.equal(localStorage.getItem(journal), null);
    assert.equal(life.homeUnsent('todo'), false);
    previous = refused;
  }

  // The backend kept a first edit, then the second, but the first reply
  // was delayed. It cannot clear the new journal or regress the confirmed view.
  const first = todo('first rapid edit'), second = todo('last rapid edit');
  const kept = Promise.withResolvers<void>(), reply = Promise.withResolvers<void>();
  write = async (name,args) => {
    const answer = await actual(name,args);
    if (args.json === first) { kept.resolve(); await reply.promise; }
    return answer;
  };
  const older = b.state.setState('todo', first);
  try {
    await kept.promise;
    await b.state.setState('todo', second);
    assert.equal(b.state.getState('todo'), second);
    assert.equal(await durable(), second);
  } finally { reply.resolve(); await older; write = actual; }
  await life.settled();
  assert.equal(await remote(), second);
  assert.equal(b.state.getState('todo'), second);
  assert.equal(life.homeUnsent('todo'), false);
});
