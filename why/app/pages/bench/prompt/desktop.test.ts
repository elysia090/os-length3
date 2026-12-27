import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {registerHooks} from 'node:module';
import {test, type TestContext} from 'node:test';
import {setImmediate as nextTurn} from 'node:timers/promises';
import {gzipSync} from 'node:zlib';
import {mockIPC} from '@tauri-apps/api/mocks';
import {Core} from '../../../../api/abi.ts';
import {MemoryFS, WASI} from '../../../../api/wasi.ts';
import {buildCoreWasm} from '../../../../build/core-wasm.ts';

function globalFor(t: TestContext, name: string, value: unknown) {
  const old = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, {configurable: true, value, writable: true});
  t.after(() => { if (old) Object.defineProperty(globalThis, name, old); else Reflect.deleteProperty(globalThis, name); });
}

/** A fresh host module graph: rootHere remembers the one IPC answer for the lifetime of an actual window. */
function desktopWindow(t: TestContext, native: boolean, invoke: Parameters<typeof mockIPC>[0]) {
  globalFor(t, 'window', globalThis);
  globalFor(t, '__TAURI_INTERNALS__', {});
  globalFor(t, '__TAURI_EVENT_PLUGIN_INTERNALS__', {});
  globalFor(t, 'location', new URL('https://tauri.localhost/forge'));
  const calls: {command: string; payload: unknown}[] = [];
  mockIPC((command, payload) => {
    calls.push({command, payload});
    if (command === 'root_native') return {native, why: native ? null : 'translated desktop'};
    return invoke(command, payload);
  });
  // The mock only supplies the Tauri IPC boundary. The product still imports the real JS adapter.
  const suffix = native ? 'tauri-native-check' : 'tauri-translated-check';
  const why = new URL('../../../', import.meta.url).href;
  const hook = registerHooks({resolve(specifier, context, next) {
    const found = next(specifier, context);
    if (!context.parentURL?.includes(`?${suffix}`) || !found.url.startsWith(why) || !found.url.endsWith('.ts')) return found;
    return {...found, url: `${found.url}?${suffix}`};
  }});
  t.after(() => hook.deregister());
  const load = (relative: string) => import(new URL(`${relative}?${suffix}`, import.meta.url).href);
  return {calls, load};
}

const sha = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const encoder = new TextEncoder();
const minimalWasm = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
const marker = 'Saved by the desktop Core';
const rootSha = '1'.repeat(64);

function fixture(correct: boolean) {
  const assets = new Map<string, Uint8Array>();
  const blob = (bytes: Uint8Array) => {
    const id = sha(bytes), path = 'blobs/' + id + '.bin';
    assets.set(path, bytes);
    return {path, sha256: id, size: bytes.length};
  };
  const maker = blob(minimalWasm);
  const translator = {...blob(gzipSync(minimalWasm)), bytes: minimalWasm.length, work: 'test'};
  const index = {name: 'why', version: correct ? '0.0.0' : '0.0.1', sha256: rootSha, codec: 'zstd',
    translations: [], execution: {maker, programs: []}, translator, dirs: [], links: [], files: [], packs: []};
  const bytes = encoder.encode(JSON.stringify(index)), indexSha = sha(bytes), path = `index-${indexSha}.json`;
  assets.set(path, bytes);
  assets.set('webroot.json', encoder.encode(JSON.stringify({name: 'why', version: '0.0.0', sha256: rootSha,
    root: {name: 'why', profile: 'test'}, index: {path, sha256: indexSha, size: bytes.length}})));
  assets.set('muk.json', encoder.encode(JSON.stringify(maker)));
  return {assets, generation: indexSha};
}

type Frame = {
  type: string; profile?: string; generation?: string; root?: {url: string}; box?: {config: string; words: string[]};
  files?: {path: string; bytes: Uint8Array}[]; what?: Uint8Array; path?: string; cwd?: string; mirror?: string;
  screen?: boolean; cols?: number; rows?: number;
};
type RecordedWorker = {url: string; mode: string; frames: Frame[]; onmessage?: unknown};
const method = (prototype: object, name: string) => {
  const f = Reflect.get(prototype, name);
  assert.equal(typeof f, 'function', name);
  return f as (...args: unknown[]) => Promise<void>;
};

test('Tauri translated mode validates its Remote root and sends the actual archive startup contract', {timeout: 6000}, async t => {
  // A fresh desktop page has no kept Prompt writes. Node 22 does not provide this browser storage.
  globalFor(t, 'sessionStorage', Object.create(null));
  const wasm = readFileSync(buildCoreWasm({quiet: true}));
  const rust = await Core.start(new WebAssembly.Module(wasm), new WASI({fs: new MemoryFS(), env: {WHY_HOME: '/data'}}),
    () => assert.fail('synthetic desktop Core must not reach a network'));
  const repo = 'translated-check';
  assert.ok('ok' in rust.call('repo_create', {name: repo, template: 'empty'}));
  assert.ok('ok' in rust.call('repo_write', {repo, path: 'README.md', text: marker}));
  const allowed = new Set(['repo_tree', 'repo_bytes', 'prompt_bundle', 'repo_write', 'agent_key_use']);
  let afterRootListing: (() => void) | undefined;
  const desktop = desktopWindow(t, false, (command, payload) => {
    assert.equal(command, 'core', 'translated desktop must not request a native Prompt process');
    const {name, args} = payload as {name: string; args: unknown};
    assert.ok(allowed.has(name), name);
    const result = name === 'agent_key_use' ? {ok: null} : rust.call(name, args);
    if (name === 'repo_tree' && (args as {path: string}).path === '' && afterRootListing) {
      const change = afterRootListing; afterRootListing = undefined; change();
    }
    return result;
  });

  const {isNative} = await desktop.load('../../../../api/host.ts') as typeof import('../../../../api/host.ts');
  const {REMOTE_URL} = await desktop.load('../../../../shipto/connection.ts') as typeof import('../../../../shipto/connection.ts');
  const {Session} = await desktop.load('./session.ts') as typeof import('./session.ts');
  const {store} = await desktop.load('../../../../repo/repos.ts') as typeof import('../../../../repo/repos.ts');
  assert.equal(isNative, true, 'this is the Tauri frontend host route, not the web Core route');
  const base = `${REMOTE_URL}/webroot/`;
  assert.ok(base.startsWith('https://'));
  assert.notEqual(new URL(base).origin, location.origin);
  let source = fixture(false);
  const requests: string[] = [];
  t.mock.method(globalThis, 'fetch', async (input: string | URL | Request) => {
    const url = input instanceof Request ? input.url : String(input);
    assert.ok(url.startsWith(base), `unexpected network request ${url}`);
    const path = url.slice(base.length), body = source.assets.get(path);
    assert.ok(body, path);
    requests.push(path);
    return new Response(new Uint8Array(body), {headers: {'content-type': path.endsWith('.json') ? 'application/json' : 'application/octet-stream',
      'content-length': String(body.byteLength)}});
  });
  const workers: RecordedWorker[] = [];
  globalFor(t, 'Worker', class extends EventTarget {
    readonly url: string;
    readonly mode: string;
    readonly frames: Frame[] = [];
    onmessage?: unknown;
    constructor(url: URL, options: WorkerOptions) {
      super();
      // Exercise Ricebox's real in-thread byte verification, not a mock that pretends the bytes verified.
      if (url.pathname.endsWith('/check.worker.ts')) throw new Error('this host proof records the guest transport only');
      assert.match(url.pathname, /ricebox\/distribution\/runtime\/worker\.ts$/);
      this.url = url.href;
      this.mode = options.type!;
      workers.push(this);
    }
    postMessage(message: Frame) { this.frames.push(structuredClone(message)); }
  });
  const start = method(Session.prototype, 'start');
  const shell = () => {
    const reasons: string[] = [];
    const page = {repo, id: 'translated-host-witness', ended: false, live: false, worker: null, on: null,
      status: {textContent: ''}, unwatch: null as (() => void) | null,
      startWebroot: method(Session.prototype, 'startWebroot'), ownWorker: method(Session.prototype, 'ownWorker'), startNative() { assert.fail('must not select native process path'); },
      sayStarting() {}, tell() {}, fromWorker() {}, end(_label: () => string, reason: string) { reasons.push(reason); }};
    return {page, reasons, begin: () => start.call(page)};
  };

  const rejected = shell();
  await rejected.begin();
  assert.deepEqual(workers.map(w => w.frames.map(f => f.type)), [['warm']]);
  assert.equal(rejected.page.live, false);
  assert.deepEqual(rejected.reasons, ['ricebox: distribution and index disagree']);
  assert.equal(requests.filter(p => p === 'webroot.json').length, 1, 'an invalid first root has no fallback startup');

  source = fixture(true);
  const accepted = shell();
  t.after(() => accepted.page.unwatch?.());
  await accepted.begin();
  assert.deepEqual(accepted.reasons, []);
  assert.equal(accepted.page.on, 'why');
  assert.equal(accepted.page.live, true);
  assert.equal(workers.length, 2);
  const guest = workers[1]!;
  assert.equal(guest.mode, 'module');
  assert.deepEqual(guest.frames.map(f => f.type), ['warm', 'start']);
  const launch = guest.frames[1]!;
  assert.equal(launch.profile, 'canonical-aot-v1');
  assert.equal(launch.generation, source.generation);
  assert.equal(launch.root?.url, base);
  assert.equal('kept' in launch, false);
  assert.equal('activation' in launch, false);
  assert.equal(launch.cwd, '/root/' + repo);
  assert.equal(launch.mirror, launch.cwd);
  assert.deepEqual([launch.screen, launch.cols, launch.rows], [true, 80, 24]);
  const config = JSON.parse(launch.box!.config);
  assert.deepEqual(config.process.args, ['/bin/bash', '--noediting', '--rcfile', '/etc/length3/shrc', '-i']);
  assert.equal(config.process.cwd, launch.cwd);
  for (const env of [`WHY_REPO=${repo}`, 'TERM=xterm-256color', 'COLORTERM=truecolor']) {
    assert.ok(config.process.env.includes(env), env);
  }
  assert.deepEqual(launch.box!.words, ['run', '--lend', '/', '--lend', '/dev/pts/0', '--ids', '0-0', '-b', '/run/box', 'box']);
  assert.equal(new TextDecoder().decode(launch.files!.find(f => f.path === launch.cwd + '/README.md')?.bytes), marker);

  await store.write(repo, 'README.md', 'later in Forge', 'other-editor');
  await nextTurn();
  assert.deepEqual(guest.frames.map(f => f.type), ['warm', 'start', 'put']);
  assert.equal(guest.frames[2]!.path, 'README.md');
  assert.equal(new TextDecoder().decode(guest.frames[2]!.what), 'later in Forge');
  assert.deepEqual([...new Set(desktop.calls.map(({command}) => command))], ['root_native', 'core']);
  assert.equal(desktop.calls.filter(({command}) => command === 'root_native').length, 1);

  // A file no longer fits the size reserved when it was listed. The changed
  // contents must not enter a guest behind that old budget.
  for (const replacement of ['a longer file than the listed one', '']) {
    afterRootListing = () => {
      assert.ok('ok' in rust.call('repo_write', {repo, path: 'README.md', text: replacement}));
    };
    const changed = shell();
    t.after(() => changed.page.unwatch?.());
    await changed.begin();
    assert.equal(afterRootListing, undefined);
    assert.equal(changed.page.live, false, 'a changed-size overlay must not start');
    assert.deepEqual(changed.reasons, ['A repository file changed size while it was copied']);
    assert.deepEqual(workers.at(-1)!.frames.map(f => f.type), ['warm']);
  }
});

test('a native-capable Tauri window selects the separate host-command path', async t => {
  const desktop = desktopWindow(t, true, command => assert.fail('unexpected IPC ' + command));
  const {Session} = await desktop.load('./session.ts') as typeof import('./session.ts');
  const visited: string[] = [];
  const page = {ended: false, startNative: async () => { visited.push('native'); },
    startWebroot: async () => { visited.push('translated'); }, end: () => assert.fail('startup was rejected')};
  await method(Session.prototype, 'start').call(page);
  assert.deepEqual(visited, ['native']);
  assert.deepEqual(desktop.calls.map(c => c.command), ['root_native']);
});
