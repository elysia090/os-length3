import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {test, type TestContext} from 'node:test';
import {setTimeout as after} from 'node:timers/promises';
import {gzipSync} from 'node:zlib';
import {mockIPC} from '@tauri-apps/api/mocks';
import {PARTS} from '../../../ricebox/distribution/format/machine.ts';
import {Core} from '../../api/abi.ts';
import {MemoryFS, WASI} from '../../api/wasi.ts';
import {buildCoreWasm} from '../../build/core-wasm.ts';
import type {End, ShellEvents} from './shell.ts';

// The shell in the page as the desktop app runs it: the page's files, the real core behind the app's IPC, its root
// from the Remote; the Worker only records what it is told and says what a test has it say.

function globalFor(t: TestContext, name: string, value: unknown) {
  const old = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, {configurable: true, value, writable: true});
  t.after(() => { if (old) Object.defineProperty(globalThis, name, old); else Reflect.deleteProperty(globalThis, name); });
}

const sha = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const encoder = new TextEncoder(), decoder = new TextDecoder();
const minimalWasm = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);

/** A release: with an index that names another version, one to refuse. */
function release(correct: boolean) {
  const assets = new Map<string, Uint8Array>(), rootSha = '1'.repeat(64);
  const machine = Object.fromEntries(PARTS.map(name => {
    const bytes = name === 'compiler' ? minimalWasm : encoder.encode(name), stored = new Uint8Array(gzipSync(bytes)), id = sha(stored), path = `blobs/${id}.bin`;
    assets.set(path, stored);
    return [name, {path, sha256: id, size: stored.length, bytes: bytes.length}];
  }));
  const bytes = encoder.encode(JSON.stringify({name: 'why', version: correct ? '0.0.0' : '0.0.1', sha256: rootSha, codec: 'zstd', machine,
    dirs: [], links: [], files: [], packs: []}));
  const path = `index-${sha(bytes)}.json`;
  assets.set(path, bytes);
  assets.set('webroot.json', encoder.encode(JSON.stringify({name: 'why', version: '0.0.0', sha256: rootSha,
    root: {name: 'why', profile: 'test'}, index: {path, sha256: sha(bytes), size: bytes.length}})));
  return assets;
}

type Frame = {type: string; rehearsal?: {config: string}; path?: string; what?: Uint8Array; root?: {url: string}; machine?: Record<string, unknown>;
  box?: {config: string; words: string[]}; files?: {path: string; bytes: Uint8Array}[]; mirror?: string; cols?: number; rows?: number; drawsInput?: boolean; saves?: boolean; sig?: number; flush?: number};

// Built outside the test: after a change to the core this takes longer than the test may.
const core = readFileSync(buildCoreWasm({quiet: true}));

test('the shell in the page: its root checked, its copy whole, what is saved on either side in the other, its end', {timeout: 20_000}, async t => {
  globalFor(t, 'window', globalThis);
  globalFor(t, '__TAURI_INTERNALS__', {});
  globalFor(t, '__TAURI_EVENT_PLUGIN_INTERNALS__', {});
  globalFor(t, 'location', new URL('https://tauri.localhost/forge'));
  globalFor(t, 'document', {hidden: true});
  globalFor(t, 'cancelAnimationFrame', () => {});
  const memory: Record<string, string> = Object.create(null);
  Object.defineProperties(memory, {setItem: {value: (k: string, v: string) => { memory[k] = v; }}, getItem: {value: (k: string) => memory[k] ?? null},
    removeItem: {value: (k: string) => { delete memory[k]; }}});
  globalFor(t, 'sessionStorage', memory);

  const rust = await Core.start(new WebAssembly.Module(core), new WASI({fs: new MemoryFS(), env: {WHY_HOME: '/data'}}),
    () => assert.fail('the core reaches no network here'));
  const repo = 'in-the-page', readme = `/root/${repo}/README.md`;
  assert.ok('ok' in rust.call('repo_create', {name: repo, template: 'empty'}));
  assert.ok('ok' in rust.call('repo_write', {repo, path: 'README.md', text: 'as it was'}));
  const commands = new Set<string>();
  let listed: (() => void) | undefined, storing: Promise<void> | undefined;
  mockIPC(async (command, payload) => {
    commands.add(command);
    if (command === 'root_native') return {native: false, why: 'in the page'};
    const {name, args} = payload as {name: string; args: unknown};
    if (name === 'repo_put') await storing;
    const result = rust.call(name, args);
    if (name === 'repo_tree' && (args as {path: string}).path === '') { const now = listed; listed = undefined; now?.(); }
    return result;
  });
  const {REMOTE_URL} = await import('../../shipto/connection.ts');
  const {store} = await import('../../repo/repos.ts');
  const {GuestShell, readyGuest} = await import('./guest.ts');
  const base = `${REMOTE_URL}/webroot/`;
  let assets = release(false);
  t.mock.method(globalThis, 'fetch', async (input: string | URL | Request) => {
    const url = input instanceof Request ? input.url : String(input);
    assert.ok(url.startsWith(base), `unexpected network request ${url}`);
    const path = url.slice(base.length), body = assets.get(path);
    if (!body) { assert.equal(path, 'warm.json'); return new Response(null, {status: 404}); }
    return new Response(new Uint8Array(body), {headers: {'content-type': path.endsWith('.json') ? 'application/json' : 'application/octet-stream', 'content-length': String(body.length)}});
  });
  const workers: Guest[] = [];
  class Guest extends EventTarget {
    readonly frames: Frame[] = [];
    onmessage: ((e: MessageEvent) => void) | null = null;
    ended = false;
    constructor(url: URL) {
      super();
      if (url.pathname.endsWith('/check.worker.ts')) throw new Error('bytes are checked on this thread here');
      assert.match(url.pathname, /ricebox\/distribution\/runtime\/guest\/guest\.worker\.ts$/);
      workers.push(this);
    }
    postMessage(message: Frame) { this.frames.push(structuredClone(message)); }
    terminate() { this.ended = true; }
    says(data: object) { this.onmessage?.(new MessageEvent('message', {data})); }
    get heard() { return this.frames.map(f => f.type); }
  }
  globalFor(t, 'Worker', Guest);

  const open = async () => {
    const shown: string[] = [], ends: {end: End; late?: Promise<string | null>}[] = [];
    let started: string | undefined | null = null;
    const tell: ShellEvents = {starting() {}, started(note) { started = note; }, output: text => shown.push(text), modes() {}, waits() {}, changed() {},
      said: text => shown.push(`said ${text}`), ended: (end, late) => ends.push({end, late})};
    const shell = new GuestShell(repo, 'shell:test', tell, async () => [['KEY', 'of the person']]);
    t.after(() => shell.stop());
    await shell.start();
    return {shell, shown, ends, guest: workers.at(-1)!, get started() { return started; }};
  };

  const refused = await open();
  assert.deepEqual(refused.ends.map(e => e.end), [{how: 'start', why: 'ricebox: distribution and index disagree'}]);
  assert.equal(workers.length, 0);
  assets = release(true);

  // Saved while the copy is read, longer than it was listed: in the copy or put in after it, never lost.
  listed = () => { void store.write(repo, 'README.md', 'longer than it was when it was listed', 'other'); void store.put(repo, 'late.md', encoder.encode('late'), 'other'); };
  const {shell, shown, ends, guest} = await open();
  assert.equal(shell.live, true);
  const [ready, start] = guest.frames;
  assert.deepEqual([ready!.type, start!.type], ['ready', 'start']);
  assert.equal(ready!.root!.url, base);
  assert.deepEqual([start!.mirror, start!.cols, start!.rows, start!.drawsInput, start!.saves], [`/root/${repo}`, 80, 24, true, true]);
  const config = JSON.parse(start!.box!.config);
  assert.deepEqual(config.process.args, ['/bin/bash', '--noediting', '--rcfile', '/etc/length3/shrc', '-i']);
  for (const env of [`WHY_REPO=${repo}`, 'TERM=xterm-256color', 'COLORTERM=truecolor', 'KEY=of the person']) assert.ok(config.process.env.includes(env), env);
  await after(20);
  const holds = new Map(start!.files!.map(f => [f.path, decoder.decode(f.bytes)]));
  for (const put of guest.frames.slice(2)) { assert.equal(put.type, 'put'); holds.set(`/root/${repo}/${put.path}`, decoder.decode(put.what)); }
  assert.equal(holds.get(readme), 'longer than it was when it was listed');
  assert.equal(holds.get(`/root/${repo}/late.md`), 'late');

  await store.write(repo, 'README.md', 'later in Forge', 'other');
  await after(20);
  assert.deepEqual([guest.frames.at(-1)!.path, decoder.decode(guest.frames.at(-1)!.what)], ['README.md', 'later in Forge']);

  // What it writes: the line that wrote it is over once it is in the repo, and only then is more asked for.
  let stored!: () => void;
  storing = new Promise(resolve => { stored = resolve; });
  guest.says({type: 'changes', dirs: [], files: [{path: 'made.txt', bytes: encoder.encode('made'), existed: false}], removed: []});
  let over = false;
  const line = shell.lineEnded().then(() => { over = true; });
  await after(20);
  assert.deepEqual([over, guest.heard.includes('saved')], [false, false]);
  stored();
  await line;
  assert.equal(decoder.decode(await store.bytes(repo, 'made.txt')), 'made');
  await after(200);
  assert.equal(guest.heard.filter(type => type === 'saved').length, 1);

  // A letter in two pieces; and what a signal flushed is not shown.
  const letter = encoder.encode('語');
  guest.says({type: 'output', bytes: letter.slice(0, 1), epoch: 0});
  guest.says({type: 'output', bytes: letter.slice(1), epoch: 0});
  shell.signal(2);
  assert.deepEqual([guest.frames.at(-1)!.sig, guest.frames.at(-1)!.flush], [2, 1]);
  guest.says({type: 'output', bytes: encoder.encode('flushed'), epoch: 0});
  guest.says({type: 'output', bytes: encoder.encode('after'), epoch: 1});
  assert.equal(shown.join(''), '語after');

  guest.says({type: 'output-boundary', sentBytes: letter.length + 'flushedafter'.length});
  guest.says({type: 'exit', status: 7 << 8});
  assert.deepEqual(ends.map(e => e.end), [{how: 'exit', code: 7}]);
  assert.equal(await ends[0]!.late, null);
  assert.deepEqual([guest.ended, shell.live], [true, false]);
  assert.deepEqual([...commands].sort(), ['core']);

  // One that sent more than came, or a word after its last, says so.
  const cut = await open();
  cut.guest.says({type: 'output-boundary', sentBytes: 5});
  cut.guest.says({type: 'exit', status: 0});
  assert.match(await cut.ends[0]!.late ?? '', /not received completely/);
  const broken = await open();
  broken.guest.says({type: 'output-boundary', sentBytes: 0});
  broken.guest.says({type: 'output', bytes: letter, epoch: 0});
  assert.deepEqual(broken.ends.map(e => e.end.how), ['halt']);

  // A machine readied runs a box like a Prompt's ahead, with none of the person's in it, and is the one a shell takes.
  const before = workers.length;
  readyGuest(() => true);
  while (workers.length === before) await after(5);
  const {args, terminal, env} = JSON.parse(workers.at(-1)!.frames[0]!.rehearsal!.config).process;
  assert.deepEqual([args, terminal, env.some((v: string) => v.startsWith('KEY='))], [config.process.args, false, false]);
  const readied = await open();
  assert.deepEqual([workers.length, readied.guest.heard.slice(0, 2)], [before + 1, ['ready', 'start']]);
  await readied.shell.stop();
});
