import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';

type Call = {id: number; name: string};
type Packet = Call | {batch: Call[]} | {init: unknown} | {env: unknown};
class Port {
  sent: Packet[] = [];
  ended = 0;
  onerror: ((e: {message: string}) => void) | null = null;
  onmessageerror: (() => void) | null = null;
  onmessage: ((e: {data: {id: number; ok: string}}) => void) | null = null;
  postMessage(m: Packet) { this.sent.push(structuredClone(m)); }
  terminate() { this.ended++; }
  calls() { return this.sent.flatMap(m => 'batch' in m ? m.batch : 'name' in m ? [m] : []); }
  reply(id: number, ok: string) { this.onmessage?.({data: {id, ok}}); }
}

// Import fresh page state, exercising the real Worker factory and batching client.
let sample = 0;
async function page(t: TestContext) {
  const workers: Port[] = [], channels: {onmessage?: (e: {data: {paths: string[]}}) => void}[] = [];
  function install(name: string, value: unknown) {
    const old = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, {value, configurable: true});
    t.after(() => { if (old) Object.defineProperty(globalThis, name, old); else Reflect.deleteProperty(globalThis, name); });
  }
  install('Worker', class extends Port {constructor() { super(); workers.push(this); }});
  install('BroadcastChannel', class { onmessage = undefined; constructor() { channels.push(this); }});
  const url = new URL('./client.ts', import.meta.url);
  url.searchParams.set('page', String(++sample));
  const api: typeof import('./client.ts') = await import(url.href);
  return {api, workers, channels};
}

for (const type of ['error', 'messageerror'] as const) {
  test(`primary Worker ${type}: reject in-flight and queued calls, do not replay, recover on demand`, async t => {
    const {api, workers, channels} = await page(t);
    const remote = api.ask('sync_repo', {});
    const read = api.ask('repo_list', {}), shared = api.ask('repo_list', {});
    await Promise.resolve(); // primary + reader have a live request
    assert.equal(workers.length, 2);
    const [primary, reader] = workers;
    assert.deepEqual(primary.calls().map(c => c.name), ['sync_repo']);
    assert.deepEqual(reader.calls().map(c => c.name), ['repo_list']);
    const queued = api.ask('state_set', {key: 'todo', json: '[]'});
    const failed = [remote, read, shared, queued].map(p => assert.rejects(p, /injected|message/i));
    const lateReply = reader.onmessage!, lateError = primary.onerror!;
    if (type === 'error') primary.onerror!({message: 'injected host failure'});
    else primary.onmessageerror!();
    // A call issued synchronously after the failure must not join the old shared read.
    const fresh = api.ask('repo_list', {});
    await Promise.all(failed);
    assert.deepEqual(workers.map(w => w.ended), [1, 1, 0]);
    const next = workers[2], [sent] = next.calls();
    lateReply({data: {id: sent.id, ok: 'stale'}});
    lateError({message: 'late failure'});
    next.reply(sent.id, 'fresh');
    assert.deepEqual(await fresh, {ok: 'fresh'});
    assert.deepEqual(workers.flatMap(w => w.calls().map(c => c.name)), ['sync_repo', 'repo_list', 'repo_list']);
    assert.equal(channels.length, 1);
    const heard: string[][] = [];
    api.onElsewhere(paths => heard.push(paths));
    for (const channel of channels) channel.onmessage?.({data: {paths: ['repo/file']}});
    assert.deepEqual(heard, [['repo/file']]);
  });
}

test('only safe reads fall back after a reader failure; late reader replies and errors have no effect', async t => {
  const {api, workers} = await page(t);
  const write = api.ask('sync_repo', {}), read = api.ask('repo_list', {});
  await Promise.resolve();
  const [primary, reader] = workers, lateReply = reader.onmessage!, lost = reader.onerror!;
  const [sent] = reader.calls();
  lost({message: 'reader unavailable'});
  lost({message: 'duplicate'});
  assert.equal(reader.ended, 1);
  assert.deepEqual(primary.calls().map(c => c.name), ['sync_repo', 'repo_list']);
  lateReply({data: {id: sent.id, ok: 'stale'}});
  primary.reply(sent.id, 'from primary');
  primary.reply(primary.calls()[0].id, 'written once');
  assert.deepEqual(await Promise.all([read, write]), [{ok: 'from primary'}, {ok: 'written once'}]);
});

test('a failed synchronous post does not leave its calls waiting or poison a healthy Worker', async t => {
  const {api, workers} = await page(t);
  await assert.rejects(api.ask('state_set', {bad: () => {}}), /clone/i);
  const next = api.ask('repo_list', {});
  await Promise.resolve();
  assert.equal(workers.length, 1);
  const [worker] = workers;
  worker.reply(worker.calls()[0].id, 'ok');
  assert.deepEqual(await next, {ok: 'ok'});
});
