import assert from 'node:assert/strict';
import {after, test, type TestContext} from 'node:test';
import {setImmediate as turn} from 'node:timers/promises';
import type {Answer} from '../api/client.ts';
import {browserOnRemote} from '../app/testing/remote.ts';

let onTodoReply: ((answer: Answer) => Promise<void>) | undefined;
const b = await browserOnRemote({wrapCore: (ask) => async (name, args) => {
  const hold = name === 'home_sync' && args.key === 'todo' ? onTodoReply : undefined;
  if (hold) onTodoReply = undefined;
  const answer = await ask(name, args);
  if (hold) await hold(answer);
  return answer;
}});
const life = await import('./lifecycle.ts');
const todo = (title: string) => JSON.stringify([{id: 'a', title}]);
const remote = async () => (await b.remoteHome('todo')).value;

// The genuine onState listener drives Home. Stop only the independent polling
// clock; its next comparison is not part of a drain's admitted work.
const events = new EventTarget();
for (const [name, value] of [
  ['addEventListener', events.addEventListener.bind(events)],
  ['document', {addEventListener: events.addEventListener.bind(events), visibilityState: 'visible'}],
] as const) {
  const was = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, {configurable: true, value});
  after(() => { if (was) Object.defineProperty(globalThis, name, was); else Reflect.deleteProperty(globalThis, name); });
}
await b.state.setState('todo', todo('agreed before testing'));
await b.settings.syncHome('todo');
await life.begin();
await life.settled();
life.end();
after(life.end);

/** Delay one real agreement's transport before it can reach the in-process Remote. */
function holdPut(t: TestContext, ok = true) {
  const arrived = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  const inProcess = globalThis.fetch;
  let sent = 0;
  t.mock.method(globalThis, 'fetch', (async (req, init) => {
    if (req === b.URL + '/v1/home/todo' && init?.method === 'PUT' && ++sent === 1) {
      arrived.resolve();
      await release.promise;
      if (!ok) return Response.json({error: 'Fixture Remote temporarily refused the Home write'}, {status: 503});
    }
    return inProcess(req, init);
  }) as typeof globalThis.fetch);
  t.after(() => release.resolve());
  return {arrived: arrived.promise, release: release.resolve, sent: () => sent};
}

/** Only the host reply is held here: the core can accept a later local edit. */
function holdReply(t: TestContext) {
  const arrived = Promise.withResolvers<Answer>(), release = Promise.withResolvers<void>();
  assert.equal(onTodoReply, undefined);
  const hold = async (answer: Answer) => { arrived.resolve(answer); await release.promise; };
  onTodoReply = hold;
  t.after(() => {
    if (onTodoReply === hold) onTodoReply = undefined;
    release.resolve();
  });
  return {arrived: arrived.promise, release: release.resolve};
}

function drain() {
  let finished = false;
  const done = life.flush().then(() => { finished = true; });
  return {done, finished: () => finished};
}

test('flush starts and joins a queued Home edit', {timeout: 15_000}, async (t) => {
  const was = await remote(), next = todo('queued edit');
  const put = holdPut(t);
  await b.state.setState('todo', next);
  assert.equal(put.sent(), 0);
  const flushing = drain();
  await put.arrived;
  try {
    assert.equal(flushing.finished(), false);
    assert.equal(await remote(), was);
  } finally {
    put.release();
    await Promise.all([flushing.done, life.settled()]);
  }
  assert.equal(put.sent(), 1);
  assert.equal(await remote(), next);
  assert.equal(life.homeUnsent('todo'), false);
});

for (const ok of [true, false]) {
  test(`two flushes join an admitted Home edit that is ${ok ? 'accepted' : 'refused'}`, {timeout: 15_000}, async (t) => {
    const was = await remote(), next = todo(ok ? 'accepted edited TODO' : 'kept despite refusal');
    const put = holdPut(t, ok);
    await b.state.setState('todo', next);
    await put.arrived; // the normal timer, not flush, started the actual PUT
    assert.equal(life.homeUnsent('todo'), true);
    const first = drain(), second = drain();
    let before: boolean[];
    try {
      await turn();
      before = [first.finished(), second.finished()];
      assert.equal(await remote(), was);
    } finally {
      put.release();
      await Promise.all([first.done, second.done, life.settled()]);
    }

    assert.equal(put.sent(), 1);
    assert.equal(await remote(), ok ? next : was);
    assert.equal(b.state.getState('todo'), next);
    assert.equal(life.homeUnsent('todo'), !ok);
    assert.deepEqual(before, [false, false]);
  });
}

test('an earlier snapshot can finish while a later same-key agreement is still held', {timeout: 15_000}, async (t) => {
  const first = todo('first admission'), last = todo('edit made after the first drain');
  const reply = holdReply(t);
  await b.state.setState('todo', first);
  assert.ok('ok' in await reply.arrived);
  assert.equal(await remote(), first);
  const early = drain();
  await turn();
  const earlyBefore = early.finished();

  const put = holdPut(t);
  await b.state.setState('todo', last);
  const later = drain(); // admits the queued edit, behind the first
  const joins = drain(); // already queued by the coalescer; no timer is left
  reply.release();
  await put.arrived;
  let whileLater: boolean[];
  try {
    await turn();
    whileLater = [early.finished(), later.finished(), joins.finished()];
    assert.equal(await remote(), first);
  } finally {
    put.release();
    await Promise.all([early.done, later.done, joins.done, life.settled()]);
  }

  assert.equal(put.sent(), 1);
  assert.equal(await remote(), last);
  assert.equal(life.homeUnsent('todo'), false);
  assert.deepEqual([earlyBefore, ...whileLater], [false, true, false, false]);
});
