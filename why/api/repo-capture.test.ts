import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {registerHooks, stripTypeScriptTypes} from 'node:module';
import {test, type TestContext} from 'node:test';
import {Core, type Answer} from './abi.ts';
import {captureRepoView, type CapturedRepoView} from './repo-capture.ts';
import {MemoryFS, WASI} from './wasi.ts';
import {buildCoreWasm, coreWasmPath} from '../build/core-wasm.ts';

const env = {WHY_HOME: '/data', WHY_REMOTE: ''};
const text = new TextEncoder();
let moduleBytes: Uint8Array<ArrayBuffer> | undefined;
const wasm = () => moduleBytes ??= Uint8Array.from(readFileSync(process.env.CARGO_TARGET_DIR ? coreWasmPath() : buildCoreWasm({quiet: true})));
const captureRevision = {authority: 'model', generation: 7, kind: 'committed'} as const;

async function local() {
  const fs = new MemoryFS();
  const core = await Core.start(new WebAssembly.Module(wasm()), new WASI({fs, env}), () => assert.fail('unexpected repo network'));
  const reply = core.call('repo_create', {name: 'view', template: ''});
  assert.ok('ok' in reply, JSON.stringify(reply));
  return {fs, core};
}

const image = (view: CapturedRepoView) => Object.fromEntries(view.files.map(f => [f.path, Array.from(f.bytes)]));
test('a bounded capture takes the real Rust work line, preserves bytes and omits Git metadata', async () => {
  const {core, fs} = await local();
  fs.write('/data/repos/view/file', text.encode('MAIN'));
  fs.write('/data/work/view/001/sub/file', Uint8Array.of(0, 255, 17));
  fs.write('/data/work/view/001/empty', new Uint8Array());
  fs.write('/data/work/view/001/.GiT/config', text.encode('not an overlay'));
  fs.write('/data/sync/view.line', text.encode('001'));
  fs.flush();
  const view = await captureRepoView('view', captureRevision, (name, args) => core.call(name, args), async () => true);
  assert.deepEqual(view.dirs, ['/root/view', '/root/view/sub']);
  assert.deepEqual(image(view), {'/root/view/sub/file': [0, 255, 17], '/root/view/empty': []});
  assert.deepEqual(view.revision, captureRevision);
  assert.equal(view.complete, true);
  assert.equal(fs.dirty, false);
});

test('metadata limits exclude oversized bodies before reading and never admit a changed size', async () => {
  const got: string[] = [];
  const names = Array.from({length: 2001}, (_, i) => ({name: String(i), kind: 'file', size: 1}));
  const view = await captureRepoView('view', captureRevision, (name, args) => {
    if (name === 'repo_tree') return {ok: [{name: 'oversized', kind: 'file', size: (32 << 20) + 1}, ...names]};
    got.push(args.path);
    return {ok: 'YQ=='};
  }, async () => true);
  assert.equal(view.complete, false);
  assert.equal(view.files.length, 2000);
  assert.deepEqual(got, names.slice(0, 2000).map(n => n.name));

  const bytes: string[] = [];
  await captureRepoView('view', captureRevision, (name, args) => {
    if (name === 'repo_tree') return {ok: [{name: 'fits', kind: 'file', size: 31 << 20}, {name: 'over', kind: 'file', size: 2 << 20}]};
    bytes.push(args.path); return {error: 'unreadable fixture'};
  }, async () => true);
  assert.deepEqual(bytes, ['fits']);

  await assert.rejects(captureRepoView('view', captureRevision, (name) =>
    name === 'repo_tree' ? {ok: [{name: 'one', kind: 'file', size: 2}]} : {ok: 'YQ=='},
  async () => true), /changed size/);
});

test('the actual Worker capture refuses an interleaved generation and never identifies a reopened volume as the old one', async () => {
  const {core, fs} = await local();
  fs.write('/data/repos/view/a', text.encode('OLD'));
  fs.write('/data/repos/view/b', text.encode('OLD'));
  fs.flush();
  // Keep the same test seam as worker-disk.test.ts: actual worker orchestration, controlled IDB authority, actual Rust reads.
  const source = readFileSync(new URL('./worker.ts', import.meta.url), 'utf8');
  const a = source.indexOf('async function localRepoView(');
  const b = source.indexOf('/** One call, with this tab', a);
  assert.ok(a >= 0 && b > a);
  const build = new Function('state', 'captureRepoView', `
    let viewAuthority, seen = -1, volatileGeneration = 0, core, wasi;
    const fs = {dirty: false}, keeping = Promise.resolve(), readSingly = new Map();
    const current = async () => { seen = state.g; return state.volume; };
    const open = async () => state.volume;
    const generation = async () => state.g;
    const instance = async () => ({call: state.ask});
    ${stripTypeScriptTypes(source.slice(a, b))}
    return {capture: localRepoView, seen: () => seen};
  `) as (state: {g: number; volume: object; ask(name: string, args: unknown): Answer},
    capture: typeof captureRepoView) => {capture(repo: string): Promise<CapturedRepoView>; seen(): number};
  const state = {
    g: 7, volume: {}, ask(name: string, args: unknown): Answer {
      const answer = core.call(name, args);
      if (name === 'repo_bytes' && state.g === 7) {
        fs.write('/data/repos/view/b', text.encode('NEW'));
        fs.flush();
        state.g++;
      }
      return answer;
    },
  };
  const w = build(state, captureRepoView);
  await assert.rejects(w.capture('view'), /changed while it was copied/);
  assert.equal(w.seen(), -1, 'a rejected lazy read must invalidate the cached epoch immediately');
  const accepted = await w.capture('view');
  assert.equal(accepted.revision.kind, 'committed');
  assert.equal(accepted.revision.generation, 8);
  assert.deepEqual(image(accepted), {'/root/view/a': [79, 76, 68], '/root/view/b': [78, 69, 87]});
  assert.deepEqual((await w.capture('view')).revision, accepted.revision);
  state.volume = {};
  const reopened = await w.capture('view');
  assert.equal(reopened.revision.generation, accepted.revision.generation);
  assert.notEqual(reopened.revision.authority, accepted.revision.authority);
});

function setGlobal(t: TestContext, key: string, value: unknown) {
  const prior = Object.getOwnPropertyDescriptor(globalThis, key);
  Object.defineProperty(globalThis, key, {configurable: true, value, writable: true});
  t.after(() => {
    if (prior) Object.defineProperty(globalThis, key, prior); else Reflect.deleteProperty(globalThis, key);
  });
}

test('the existing client and Core Worker capture serially, with transferable bytes and a distinct volatile stamp', async (t) => {
  let transferred = 0;
  let receive: ((e: MessageEvent) => void) | null = null;
  const self = {onmessage: null as ((e: MessageEvent) => void) | null, crossOriginIsolated: false,
    location: new URL('https://repo-view.invalid/'),
    postMessage(m: {id: number} & Answer, transfer?: Transferable[]) {
      transferred += transfer?.length ?? 0;
      receive?.(new MessageEvent('message', {data: structuredClone(m, {transfer})}));
    },
  };
  let workers = 0;
  setGlobal(t, 'self', self);
  setGlobal(t, 'Worker', class {
    constructor() { workers++; }
    set onmessage(listen: (e: MessageEvent) => void) { receive = listen; }
    postMessage(data: unknown) { self.onmessage!(new MessageEvent('message', {data: structuredClone(data)})); }
  });
  setGlobal(t, 'BroadcastChannel', class { postMessage() {} });
  setGlobal(t, 'indexedDB', {open() { throw new Error('volatile test volume'); }});
  t.mock.method(console, 'warn', (...words: unknown[]) => assert.match(words.join(' '), /IndexedDB is not available/));
  t.mock.method(globalThis, 'fetch', async (url: string) => {
    assert.equal(url, 'https://repo-view.invalid/local.wasm');
    return new Response(new Uint8Array(wasm()), {headers: {'Content-Type': 'application/wasm'}});
  });
  const hooks = registerHooks({resolve(specifier, context, next) {
    if (specifier === 'virtual:why-core.wasm?url') {
      return {url: 'data:text/javascript,export default "https://repo-view.invalid/local.wasm"', shortCircuit: true};
    }
    return next(specifier, context);
  }});
  t.after(() => hooks.deregister());
  await import('./worker.ts');
  assert.ok(self.onmessage);
  const {ask, captureLocalRepo, setEnvironment} = await import('./client.ts');
  setEnvironment(env);
  assert.ok('ok' in await ask('repo_create', {name: 'view', template: ''}));
  assert.ok('ok' in await ask('repo_add', {repo: 'view', dir: '', name: 'a', text: 'OLD'}));
  const old = await captureLocalRepo('view');
  assert.equal(old.revision.kind, 'volatile');
  assert.equal(old.revision.generation, 2);
  assert.deepEqual((await captureLocalRepo('view')).revision, old.revision);
  const edited = ask('repo_write', {repo: 'view', path: 'a', text: 'NEW'});
  const next = await captureLocalRepo('view');
  assert.ok('ok' in await edited);
  assert.equal(next.revision.authority, old.revision.authority);
  assert.equal(next.revision.generation, 3);
  assert.deepEqual(image(old), {'/root/view/a': [79, 76, 68]});
  assert.deepEqual(image(next), {'/root/view/a': [78, 69, 87]});
  assert.equal(transferred, 3);
  assert.equal(workers, 1);
});
