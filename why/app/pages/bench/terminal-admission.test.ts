import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {registerHooks} from 'node:module';
import {test, type TestContext} from 'node:test';
import {ask} from '../../../api/client.ts';
import {useCore} from '../../../api/host.ts';
import {buildCoreWasm, coreWasmPath} from '../../../build/core-wasm.ts';
import {store} from '../../../repo/repos.ts';
import {Session} from './terminal.ts';

const turn = () => new Promise<void>(resolve => setImmediate(resolve));
function globalFor(t: TestContext, name: string, value: unknown) {
  const old = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, {configurable: true, value, writable: true});
  t.after(() => { if (old) Object.defineProperty(globalThis, name, old); else Reflect.deleteProperty(globalThis, name); });
}

/** The actual Core client and owning Worker use the real WASI Core through a local message loop. */
async function localWriter(t: TestContext) {
  const redirects = registerHooks({resolve(specifier, context, next) {
    return specifier === 'virtual:why-core.wasm?url'
      ? {url: 'data:text/javascript,export default "https://prompt-fence.invalid/local.wasm"', shortCircuit: true}
      : next(specifier, context);
  }});
  t.after(() => redirects.deregister());
  const wasm = readFileSync(process.env.CARGO_TARGET_DIR ? coreWasmPath() : buildCoreWasm({quiet: true}));
  t.mock.method(globalThis, 'fetch', async (url: string) => {
    assert.equal(url, 'https://prompt-fence.invalid/local.wasm');
    return new Response(new Uint8Array(wasm), {headers: {'Content-Type': 'application/wasm'}});
  });
  t.mock.method(console, 'warn', (...words: unknown[]) => assert.match(words.join(' '), /IndexedDB is not available/));
  globalFor(t, 'indexedDB', {open() { throw new Error('volatile test volume'); }});
  globalFor(t, 'BroadcastChannel', class { postMessage() {} });
  globalFor(t, 'location', new URL('https://prompt-fence.invalid/forge'));
  type Message = {id?: number; name?: string; args?: {repo?: string; path?: string}; repoCapture?: string; repoRevision?: unknown; ok?: unknown};
  const pipe: {request?: (m: Message) => void; answer?: (m: Message, send: () => void) => void} = {};
  let read: ((event: MessageEvent) => void) | undefined;
  const scope = {location: globalThis.location, crossOriginIsolated: false,
    onmessage: null as ((event: MessageEvent) => void) | null,
    postMessage(data: Message, transfer?: Transferable[]) {
      const answer = structuredClone(data, {transfer});
      const send = () => queueMicrotask(() => read!(new MessageEvent('message', {data: answer})));
      if (pipe.answer) pipe.answer(answer, send); else send();
    },
  };
  globalFor(t, 'self', scope);
  globalFor(t, 'Worker', class {
    set onmessage(fn: (event: MessageEvent) => void) { read = fn; }
    postMessage(data: Message) {
      const request = structuredClone(data);
      pipe.request?.(request);
      queueMicrotask(() => scope.onmessage!(new MessageEvent('message', {data: request})));
    }
  });
  await import('../../../api/worker.ts');
  return pipe;
}

type GuestMessage = {type: string; path?: string; token?: string; files?: {path: string; bytes: Uint8Array}[]; foregroundFence?: true};
function guestFor() {
  const messages: GuestMessage[] = [], errors: string[] = [];
  const worker = Object.assign(new EventTarget(), {onmessage: null as ((event: {data: GuestMessage}) => void) | null,
    postMessage: (data: GuestMessage) => messages.push(structuredClone(data))});
  const session = {repo: '', id: 'session', ended: false, detachWorker: null as (() => void) | null, worker: null as typeof worker | null, live: false,
    status: {textContent: ''}, unwatch: null as (() => void) | null, tell() {}, fromWorker() {},
    ownWorker: Reflect.get(Session.prototype, 'ownWorker'),
    end(_label: () => string, reason: string) {
      errors.push(reason); this.detachWorker?.(); this.unwatch?.(); this.unwatch = null;
      this.worker?.postMessage({type: 'retire'}); worker.onmessage = null; this.worker = null;
    },
  };
  const start = Reflect.get(Session.prototype, 'startPublishedWebroot');
  return {session, messages, errors, start: (repo: string): Promise<void> => {
    session.repo = repo;
    return start.call(session, {worker: () => worker, activation: {}, base: '/published/'});
  }, prepared: () => worker.onmessage?.({data: {type: 'foreground-prepared', token: 'exact-owner-challenge'}})};
}

test('indexed WHY uses the current writer seal before publishing one guest permit', {timeout: 6000}, async (t) => {
  const pipe = await localWriter(t);
  t.after(() => useCore(ask));
  async function start(caseTest: TestContext, repo: string) {
    useCore(ask);
    await store.create(repo, 'empty');
    await store.add(repo, '', 'edited', 'OLD');
    await store.add(repo, '', 'deleted', 'DELETE-ME');
    const box = Promise.withResolvers<void>(), captured = Promise.withResolvers<void>();
    useCore((name, args) => name === 'prompt_bundle' ? box.promise.then(() => ask(name, args)) : ask(name, args));
    let captureId: number | undefined;
    pipe.request = m => { if (m.repoCapture === repo) captureId = m.id; };
    pipe.answer = (m, send) => { if (captureId !== undefined && m.id === captureId) captured.resolve(); send(); };
    const guest = guestFor(), launch = guest.start(repo);
    caseTest.after(() => { box.resolve(); guest.session.unwatch?.(); pipe.request = undefined; pipe.answer = undefined; });
    await captured.promise;
    await turn();
    assert.deepEqual(guest.messages, []);
    return {...guest, box, launch};
  }

  await t.test('stable bytes are approved once, then a real outside update uses ordinary file messages', async (t) => {
    const p = await start(t, 'stable-start');
    p.box.resolve(); await p.launch;
    assert.deepEqual(p.messages.map(m => m.type), ['activate']);
    assert.equal(p.messages[0]!.foregroundFence, true);
    assert.equal(p.session.live, false);
    p.prepared(); p.prepared(); await turn();
    assert.equal(p.session.live, true);
    assert.deepEqual(p.messages.map(m => m.type), ['activate', 'foreground-permit']);
    assert.equal(p.messages[1]!.token, 'exact-owner-challenge');
    await store.write('stable-start', 'edited', 'AFTER', 'forge'); await turn();
    assert.deepEqual(p.messages.map(m => m.type), ['activate', 'foreground-permit', 'put']);
    assert.equal(p.messages[2]!.path, 'edited');
  });

  await t.test('committed edit and delete after capture but before subscription are not admitted even without notice', async (t) => {
    const repo = 'changed-start', p = await start(t, repo);
    // Call the writer directly: the result must not depend on a page notification winning the race.
    assert.ok('ok' in await ask('repo_write', {repo, path: 'edited', text: 'NEW'}));
    assert.ok('ok' in await ask('repo_remove', {repo, path: 'deleted'}));
    assert.equal((await store.read(repo, 'edited')).text, 'NEW');
    await assert.rejects(store.read(repo, 'deleted'));
    p.box.resolve(); await p.launch;
    assert.equal(p.messages[0]!.files!.some(f => f.path.endsWith('/deleted')), true, 'the held image was actually old');
    p.prepared(); await turn();
    assert.deepEqual(p.messages.map(m => m.type), ['activate', 'retire']);
    assert.equal(p.session.live, false);
    assert.match(p.errors[0]!, /repository changed/);
  });

  for (const kind of ['pathless', 'precise'] as const) await t.test(`a ${kind} notice vetoes a true check still in flight`, async (t) => {
    const repo = `${kind}-start`, p = await start(t, repo);
    p.box.resolve(); await p.launch;
    let checkId: number | undefined;
    const held = Promise.withResolvers<() => void>();
    pipe.request = m => { if (m.repoRevision) checkId = m.id; };
    pipe.answer = (m, send) => {
      if (checkId === undefined || m.id !== checkId) { send(); return; }
      assert.equal(m.ok, true);
      held.resolve(send);
    };
    p.prepared();
    const send = await held.promise;
    if (kind === 'pathless') store.changedOutside(repo, 'elsewhere');
    else {
      await store.write(repo, 'edited', 'AFTER-SEAL', 'forge');
      assert.equal((await store.read(repo, 'edited')).text, 'AFTER-SEAL');
    }
    send(); await turn();
    assert.deepEqual(p.messages.map(m => m.type), ['activate', 'retire']);
    assert.equal(p.session.live, false);
    assert.match(p.errors[0]!, /repository changed/);
  });

  await t.test('an outside-path notice vetoes a true seal before the change has been read', async t => {
    const repo = 'outside-start', p = await start(t, repo);
    p.box.resolve(); await p.launch;
    let checkId: number | undefined, readId: number | undefined;
    const seal = Promise.withResolvers<() => void>(), classified = Promise.withResolvers<() => void>();
    pipe.request = m => {
      if (m.repoRevision) checkId = m.id;
      if (m.name === 'repo_read' && m.args?.repo === repo && m.args.path === 'edited') readId = m.id;
    };
    pipe.answer = (m, send) => {
      if (checkId !== undefined && m.id === checkId) { assert.equal(m.ok, true); seal.resolve(send); }
      else if (readId !== undefined && m.id === readId) classified.resolve(send);
      else send();
    };
    p.prepared();
    const sendSeal = await seal.promise;
    assert.ok('ok' in await ask('repo_write', {repo, path: 'edited', text: 'NEW'}));
    const notice = store.changedPaths(repo, ['edited'], 'elsewhere');
    const sendClassified = await classified.promise;
    try {
      sendSeal(); await turn();
      assert.deepEqual(p.messages.map(m => m.type), ['activate', 'retire']);
      assert.equal(p.session.live, false);
      assert.match(p.errors[0]!, /repository changed/);
    } finally { sendClassified(); await notice; }
  });
});
