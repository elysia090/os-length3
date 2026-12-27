import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {test} from 'node:test';
import {requireStandardFileOwner} from '../../format/manifest.ts';
import {ActivationMirror} from '../activation-mirror.ts';
import {WorkerLifetime} from '../worker-lifetime.ts';

// Run the actual activation/retirement dispatch up to the foreground start arm. The loader's
// authentication result stands in for the release, and no emulated program is started by this unit.
function entry() {
  const source = readFileSync(new URL('../guest-worker.ts', import.meta.url), 'utf8');
  const fields = source.slice(source.indexOf('const activationFields ='), source.indexOf('const resizeRequest ='));
  const at = source.indexOf('let loadActivation:');
  const end = source.indexOf("  if (data.type === 'terminal-resize' &&", at);
  assert.ok(fields && at >= 0 && end > at);
  const ready = Promise.withResolvers<{generation: string}>();
  const messages: {type: string; token?: string; message?: string}[] = [], starts: unknown[] = [];
  const scope = {onmessage: null as ((event: {data: unknown}) => Promise<void>) | null, postMessage: (message: typeof messages[number]) => messages.push(message)};
  new Function('self', 'load', 'lifetime', 'ActivationMirror', 'requireStandardFileOwner', 'starts', `
    const location = new URL('https://test.invalid/');
    const canRunApart = () => false, ordinaryOverlays = () => {}, checkSelection = () => {};
    const activated = async content => content;
    const observers = {close() {}, release() {}}, observations = observers, observerOwner = observers;
    const rehearsalTimers = new Set(), executionOwners = new Set();
    let readied, keep = null, mirror = null, mirrorOwner = null, idle, waking, kernel = null;
    let gatheredBytes = 0, abandonedAfterBoundary = 0;
    const failed = error => self.postMessage({type: 'error', message: error.message});
    const forgetTerminalResize = () => {};
    ${stripTypeScriptTypes(fields + source.slice(at, end).replace('export function serveGuest', 'function serveGuest') + '\nstarts.push(data);\n}')}
    serveGuest(load);
  `)(scope, () => ready.promise, new WorkerLifetime(), ActivationMirror, requireStandardFileOwner, starts);
  return {ready, messages, starts, send: (data: unknown) => scope.onmessage!({data})};
}

const activate = {type: 'activate', activation: {}, base: 'https://test.invalid/webroot/', cwd: '/root/repo',
  mirror: '/root/repo', box: {}, foregroundFence: true};
const turn = () => new Promise<void>(resolve => setImmediate(resolve));

test('a fenced guest cannot enter foreground before authentication and its own one-use permit', async () => {
  const a = entry();
  const pending = a.send(activate);
  await a.send({type: 'foreground-permit', token: 'early'});
  assert.equal(a.messages.length, 0);
  assert.equal(a.starts.length, 0);
  a.ready.resolve({generation: 'fixed-root'});
  await turn();
  assert.deepEqual(a.messages.map(m => m.type), ['foreground-prepared']);
  assert.equal(a.starts.length, 0);
  await a.send({type: 'foreground-permit', token: 'wrong'});
  assert.equal(a.starts.length, 0);
  const permit = {type: 'foreground-permit', token: a.messages[0]!.token};
  await a.send(permit);
  await pending;
  await a.send(permit);
  assert.equal(a.starts.length, 1);
  assert.equal((a.starts[0] as {type: string}).type, 'start');
  assert.equal('foregroundFence' in (a.starts[0] as object), false);
  assert.equal(a.messages.some(m => m.type === 'error'), false);
});

test('retirement aborts a waiting fence; a later permit cannot create a foreground', async () => {
  const a = entry();
  a.ready.resolve({generation: 'fixed-root'});
  const pending = a.send(activate);
  await turn();
  const token = a.messages[0]!.token;
  assert.ok(token);
  await a.send({type: 'retire'});
  await pending;
  await a.send({type: 'foreground-permit', token});
  assert.deepEqual(a.messages.map(m => m.type), ['foreground-prepared', 'retiring']);
  assert.equal(a.starts.length, 0);
});

test('Starter without a mutable repo uses no extra handshake; rejected auth never challenges', async () => {
  const starter = entry();
  const {foregroundFence, mirror, ...noRepo} = activate;
  starter.ready.resolve({generation: 'fixed-root'});
  await starter.send(noRepo);
  assert.equal(starter.starts.length, 1);
  assert.deepEqual(starter.messages, []);
  const refused = entry();
  const pending = refused.send(activate);
  refused.ready.reject(new Error('invalid release pin'));
  await pending;
  assert.deepEqual(refused.messages, [{type: 'error', message: 'invalid release pin'}]);
  assert.deepEqual(refused.starts, []);
  const legacy = entry();
  await legacy.send({type: 'start'});
  assert.match(legacy.messages[0]!.message!, /does not accept legacy/);
  assert.deepEqual(legacy.starts, []);
});
