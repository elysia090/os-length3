import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';

type Call = {id: number; name: string};
type Packet = (Call | {batch: Call[]} | {init: {tab: string}} | {env: unknown}) & {refresh?: true};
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
  const workers: Port[] = [], channels: {onmessage?: (e: {data: {from?: string; paths: string[]}}) => void}[] = [];
  let failNext = false;
  function install(name: string, value: unknown) {
    const old = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, {value, configurable: true});
    t.after(() => { if (old) Object.defineProperty(globalThis, name, old); else Reflect.deleteProperty(globalThis, name); });
  }
  install('Worker', class extends Port {
    constructor() {
      super();
      if (failNext) { failNext = false; throw new Error('reader could not start'); }
      workers.push(this);
    }
  });
  install('BroadcastChannel', class { onmessage = undefined; constructor() { channels.push(this); }});
  const url = new URL('./client.ts', import.meta.url);
  url.searchParams.set('page', String(++sample));
  const api: typeof import('./client.ts') = await import(url.href);
  return {api, workers, channels, refuseNextWorker: () => {failNext = true;}};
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

test('foreign notices mark the batch requested by listeners, without another message', async t => {
  const {api, workers, channels} = await page(t);
  api.start();
  const [primary] = workers, [channel] = channels, init = primary.sent[0];
  assert.ok('init' in init);
  let asked = 0;
  const pending: ReturnType<typeof api.ask>[] = [];
  api.onElsewhere(() => {
    asked++;
    pending.push(api.ask('repo_read', {path: 'one'}), api.ask('repo_read', {path: 'two'}));
  });
  channel.onmessage?.({data: {from: init.init.tab, paths: ['repo/one']}});
  assert.equal(asked, 0);
  const clean = api.ask('repo_names', {});
  await Promise.resolve();
  const initial = primary.sent.at(-1)!;
  assert.ok('name' in initial);
  assert.equal(Object.hasOwn(initial, 'refresh'), false);
  primary.reply(initial.id, 'old');
  await clean;

  channel.onmessage?.({data: {from: 'other', paths: ['repo/one']}});
  channel.onmessage?.({data: {from: 'other', paths: ['repo/two']}});
  await Promise.resolve();
  assert.equal(asked, 2);
  assert.equal(primary.sent.length, 3); // initialization, preceding read, one coalesced batch
  const noticed = primary.sent[2];
  assert.ok('batch' in noticed);
  assert.equal(noticed.refresh, true);
  assert.equal(noticed.batch.length, 4); // Each notice invalidates sharing, not the already queued reads.
  for (const call of noticed.batch) primary.reply(call.id, 'fresh');
  assert.deepEqual(await Promise.all(pending), Array.from({length:4}, () => ({ok:'fresh'})));

  const after = api.ask('repo_list', {});
  await Promise.resolve();
  const unmarked = primary.sent.at(-1)!;
  assert.ok('name' in unmarked);
  assert.equal(Object.hasOwn(unmarked, 'refresh'), false);
  primary.reply(unmarked.id, 'fresh');
  await after;
});

test('failed cloning and an environment update do not consume the pending refresh', async t => {
  const {api, workers, channels} = await page(t);
  api.start();
  const [primary] = workers;
  channels[0].onmessage?.({data: {from: 'other', paths: ['repo/file']}});
  api.setEnvironment({WHY_DEVICE: 'test'});
  await assert.rejects(api.ask('state_set', {uncloneable() {}}), /clone/i);
  assert.equal(primary.sent.length, 2);
  assert.equal(Object.hasOwn(primary.sent[1], 'refresh'), false);
  const pending = api.ask('repo_read', {path: 'file'});
  await Promise.resolve();
  const actual = primary.sent[2];
  assert.ok('name' in actual);
  assert.equal(actual.refresh, true);
  primary.reply(actual.id, 'fresh');
  assert.deepEqual(await pending,{ok:'fresh'});
});

for (const failure of ['startup', 'running'] as const) {
  test(`reader ${failure} failure leaves the ordered refresh on its primary fallback`, async t => {
    const {api, workers, channels, refuseNextWorker} = await page(t);
    const remote = api.ask('sync_repo', {});
    await Promise.resolve();
    const [primary] = workers;
    channels[0].onmessage?.({data: {from: 'other', paths: ['repo/file']}});
    if (failure === 'startup') refuseNextWorker();
    const pending = api.ask('repo_read', {path: 'file'});
    await Promise.resolve();
    if (failure === 'running') {
      const reader = workers[1];
      const reading = reader.sent[1];
      assert.ok('name' in reading);
      assert.equal(Object.hasOwn(reading, 'refresh'), false);
      reader.onerror!({message: 'reader stopped'});
    }
    assert.equal(primary.sent.length, 3);
    const direct = primary.sent[2];
    assert.ok('name' in direct);
    assert.equal(direct.name, 'repo_read');
    assert.equal(direct.refresh, true);
    primary.reply(primary.calls()[0].id, 'remote answered');
    primary.reply(direct.id, 'fresh');
    assert.deepEqual(await Promise.all([remote,pending]), [{ok:'remote answered'}, {ok:'fresh'}]);
  });
}

test('a discarded primary has no warm state for its successor to invalidate', async t => {
  const {api, workers, channels} = await page(t);
  api.start();
  channels[0].onmessage?.({data: {from: 'other', paths: ['repo/file']}});
  workers[0].onerror!({message: 'primary stopped'});
  const pending = api.ask('repo_read', {path: 'file'});
  await Promise.resolve();
  const next = workers[1], sent = next.sent[1];
  assert.ok('name' in sent);
  assert.equal(Object.hasOwn(sent, 'refresh'), false);
  next.reply(sent.id,'cold');
  assert.deepEqual(await pending,{ok:'cold'});
});
