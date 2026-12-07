import assert from 'node:assert/strict';
import {test} from 'node:test';
import type {Change} from '../../../repo/repos.ts';
import {mirror} from './repo-copy.ts';
import type {Source} from './repo-copy.ts';

/** A repo's changes told by hand, and its files' bytes as the test says they are (a path not there cannot be read). */
function told(files: Record<string, Uint8Array | Promise<Uint8Array>> = {}) {
  const heard = new Set<(c: Change) => void>();
  const source: Source = {
    onChange: (listen) => { heard.add(listen); return () => heard.delete(listen); },
    bytes: async (_repo, path) => { if (!(path in files)) throw new Error(`There is no ${path}`); return files[path]; },
  };
  return {source, tell: (c: Change) => { for (const f of heard) f(c); }};
}
const dec = new TextDecoder();
/** What was put, a line each: a file's bytes as text, a folder, or gone. */
const line = (m: {path: string; what: Uint8Array | 'dir' | null}) =>
  `${m.path} ${m.what === null ? 'gone' : m.what === 'dir' ? 'dir' : JSON.stringify(dec.decode(m.what))}`;
const settled = () => new Promise<void>((done) => setTimeout(done, 20));

test('what is saved elsewhere reaches the shell\'s copy: a file as its text, a folder, a removal; the shell\'s own and the repo as a whole do not', async () => {
  const {source, tell} = told();
  const put: string[] = [];
  const stop = mirror('notes', 'shell-1', (m) => put.push(line(m)), source);
  tell({repo: 'notes', path: 'a.md', what: 'file', text: 'a\n'});
  tell({repo: 'notes', path: 'docs', what: 'dir'});
  tell({repo: 'notes', path: 'old.md', what: 'removed'});
  tell({repo: 'notes', path: 'mine.md', what: 'file', text: 'mine\n', by: 'shell-1'});
  tell({repo: 'trip', path: 'b.md', what: 'file', text: 'b\n'});
  tell({repo: 'notes', path: '', what: 'repo'});
  await settled();
  stop();
  assert.deepEqual(put, ['a.md "a\\n"', 'docs dir', 'old.md gone']);
});

test('a file told unread is read again and put as its bytes, never as an empty file; an empty file is put empty', async () => {
  const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0, 0xff, 0xfe]);
  const {source, tell} = told({'mark.png': png});
  const put: {path: string; what: Uint8Array | 'dir' | null}[] = [];
  const stop = mirror('notes', 'shell-1', (m) => put.push(m), source);
  tell({repo: 'notes', path: 'mark.png', what: 'unread'});
  tell({repo: 'notes', path: 'empty.txt', what: 'file', text: ''});
  // Not to be read (too large for the copy, or gone again): the copy keeps what it has, nothing is put.
  tell({repo: 'notes', path: 'huge.bin', what: 'unread'});
  await settled();
  stop();
  assert.deepEqual(put.map((m) => m.path), ['mark.png', 'empty.txt']);
  assert.deepEqual(put[0].what, png);
  assert.deepEqual(put[1].what, new Uint8Array());
});

test('what was saved after a file being read again does not reach the copy before it; nothing is put once stopped', async () => {
  let ready!: (bytes: Uint8Array) => void;
  const slow = new Promise<Uint8Array>((done) => { ready = done; });
  const {source, tell} = told({'big.bin': slow});
  const put: string[] = [];
  const stop = mirror('notes', 'shell-1', (m) => put.push(line(m)), source);
  tell({repo: 'notes', path: 'big.bin', what: 'unread'});
  tell({repo: 'notes', path: 'big.bin', what: 'removed'});
  tell({repo: 'notes', path: 'after.md', what: 'file', text: 'after\n'});
  await settled();
  assert.deepEqual(put, []);
  ready(new TextEncoder().encode('bytes'));
  await settled();
  assert.deepEqual(put, ['big.bin "bytes"', 'big.bin gone', 'after.md "after\\n"']);
  // A move is the old path gone and what is at the new one, in that order.
  tell({repo: 'notes', path: 'after.md', what: 'removed', to: 'later.md'});
  tell({repo: 'notes', path: 'later.md', what: 'file', text: 'after\n', from: 'after.md'});
  await settled();
  assert.deepEqual(put.slice(3), ['after.md gone', 'later.md "after\\n"']);
  stop();
  tell({repo: 'notes', path: 'late.md', what: 'file', text: 'late\n'});
  await settled();
  assert.equal(put.length, 5);
});


// Writeback is a why repo adapter, not an implicit persistent disk in ricebox.
import {store} from '../../../repo/repos.ts';
import {WriteBack, writeLeftBack} from './repo-copy.ts';

function journal(t: import('node:test').TestContext) {
  const before = Object.getOwnPropertyDescriptor(globalThis, 'sessionStorage');
  const memory: Record<string, string> = {};
  Object.defineProperties(memory, {
    setItem: {value: (k: string, v: string) => { memory[k] = v; }},
    getItem: {value: (k: string) => memory[k] ?? null},
    removeItem: {value: (k: string) => { delete memory[k]; }},
  });
  Object.defineProperty(globalThis, 'sessionStorage', {configurable: true, value: memory});
  t.after(() => { if (before) Object.defineProperty(globalThis, 'sessionStorage', before); else Reflect.deleteProperty(globalThis, 'sessionStorage'); });
  return memory;
}
const changed = (bytes = new Uint8Array([1])) => ({dirs: [], files: [{path: 'same.txt', bytes, existed: true}], removed: []});

test('completed writes release the pending file allowance instead of exhausting a long session', async (t) => {
  journal(t);
  let written = 0;
  t.mock.method(store, 'put', async () => { written++; return 1; });
  const skipped: string[] = [];
  const copy = new WriteBack('notes', 'shell', (s) => skipped.push(s));
  for (let i = 0; i < 2001; i++) { copy.write(changed()); await new Promise<void>((r) => setImmediate(r)); }
  assert.equal(written, 2001);
  assert.deepEqual(skipped, []);
});

test('completed writes release the pending byte allowance', async (t) => {
  journal(t);
  let written = 0;
  t.mock.method(store, 'put', async () => { written++; return 1; });
  const copy = new WriteBack('notes', 'shell', () => {});
  const bytes = new Uint8Array(1 << 20);
  for (let i = 0; i < 33; i++) { copy.write(changed(bytes)); await new Promise<void>((r) => setImmediate(r)); }
  assert.equal(written, 33);
});

test('failed writes keep their recovery journal and later writes cannot be replayed behind them', async (t) => {
  const kept = journal(t);
  let calls = 0;
  t.mock.method(store, 'put', async () => { if (++calls === 1) throw new Error('disk temporarily unavailable'); return 1; });
  const skipped: string[] = [];
  const copy = new WriteBack('notes', 'shell', (s) => skipped.push(s));
  copy.write(changed(new Uint8Array([1])));
  await settled();
  assert.equal(Object.keys(kept).length, 1, 'the failed write must survive a reload');
  assert.equal((await copy.write(changed(new Uint8Array([2])))).storeAccepted, true);
  assert.equal(calls, 3, 'the failed edit was retried before the newer one was written');
  assert.equal(Object.keys(kept).length, 0, 'both confirmed edits leave the journal in order');
  assert.equal(skipped.length, 1);
});

test('a burst exceeding the live file allowance spools complete ordered changes, not dropped paths', async t => {
  const kept = journal(t);
  const sent: number[] = [], notes: string[] = [];
  t.mock.method(store, 'put', async (_r: string, _p: string, b: Uint8Array) => { sent.push(b[0]); return 1; });
  const back = new WriteBack('burst', 'shell', note => notes.push(note));
  const receipts = Array.from({length: 2001}, (_, i) => back.write(changed(Uint8Array.of(i % 251))));
  assert.equal(Object.keys(kept).length, 2001, 'the last edit must be in tab storage before JS yields');
  assert.ok((await Promise.all(receipts)).every(r => r.storeAccepted));
  assert.deepEqual(sent, Array.from({length: 2001}, (_, i) => i % 251));
  assert.deepEqual(notes, []);
  assert.equal(Object.keys(kept).length, 0);
});

test('a full live byte budget can spool a following change; another repo need not wait for it', async t => {
  const kept = journal(t), sent: string[] = [];
  const big = new Uint8Array(32 << 20);
  let release!: () => void;
  const gate = new Promise<void>(r => { release = r; });
  t.mock.method(store, 'put', async (r: string, p: string, b: Uint8Array) => {
    if (b === big) await gate;
    sent.push(r + ':' + p + ':' + b.length); return 1;
  });
  const notes: string[] = [], back = new WriteBack('byte-burst', 'a', n => notes.push(n));
  const first = back.write(changed(big)), second = back.write(changed(Uint8Array.of(20)));
  assert.equal(Object.keys(kept).length, 1, 'bounded spill stores the waiting byte, not another 32 MiB');
  const other = new WriteBack('other-burst', 'b', () => {});
  assert.equal((await other.write(changed())).storeAccepted, true);
  release();
  assert.deepEqual((await Promise.all([first, second])).map(r => r.storeAccepted), [true, true]);
  assert.deepEqual(sent, ['other-burst:same.txt:1','byte-burst:same.txt:33554432','byte-burst:same.txt:1']);
  assert.deepEqual(notes, []);
});

test('the key-only spool is bounded too and releases its slots after draining', async t => {
  const kept = journal(t), notes: string[] = [];
  t.mock.method(store, 'put', async () => 1);
  const back = new WriteBack('bounded-spill', 'shell', n => notes.push(n));
  const first = back.write(changed(new Uint8Array(32 << 20)));
  const pending = Array.from({length:2000}, (_, i) => back.write(changed(Uint8Array.of(i % 251))));
  const noRoom = back.write(changed(Uint8Array.of(99)));
  assert.equal(Object.keys(kept).length, 2000);
  const refusal = await noRoom;
  assert.equal(refusal.storeAccepted, false); assert.equal(refusal.journalCreated, false);
  assert.match(notes.join(' '), /keep.*open/i);
  assert.ok((await Promise.all([first, ...pending])).every(r => r.storeAccepted));
  assert.ok((await back.write(changed(Uint8Array.of(99)))).storeAccepted);
  assert.equal(Object.keys(kept).length, 0);
});

test('an exhausted physical tab journal refuses overflow honestly; explicit re-save still works', async t => {
  const kept = journal(t), sent: number[] = [], notes: string[] = [];
  const big = new Uint8Array(32 << 20);
  const back = new WriteBack('spool-denied', 'shell', n => notes.push(n));
  Object.defineProperty(globalThis, 'sessionStorage', {configurable:true, value: {
    getItem: () => null, setItem: () => { throw Error('quota'); }, removeItem: () => {},
  }});
  t.mock.method(store, 'put', async (_r: string, _p: string, b: Uint8Array) => { sent.push(b.length); return 1; });
  const first = back.write(changed(big)), second = back.write(changed(Uint8Array.of(2)));
  assert.equal((await first).storeAccepted, true);
  const refusal = await second;
  assert.equal(refusal.storeAccepted, false); assert.equal(refusal.journalCreated, false);
  assert.deepEqual(refusal.skipped, ['same.txt']); assert.match(notes.join(' '), /keep.*open/i);
  Object.defineProperty(globalThis, 'sessionStorage', {configurable:true, value:kept});
  assert.equal((await back.write(changed(Uint8Array.of(3)))).storeAccepted, true);
  assert.deepEqual(sent, [big.length, 1]);
});

test('loss of a spill key cannot publish empty bytes or block a later explicit save forever', async t => {
  const kept = journal(t), sent: number[] = [], notes: string[] = [];
  t.mock.method(store, 'put', async (_r: string, _p: string, b: Uint8Array) => { sent.push(b[0]); return 1; });
  const back = new WriteBack('spool-cleared', 'shell', n => notes.push(n));
  const first = back.write(changed(new Uint8Array(32 << 20)));
  const second = back.write(changed(Uint8Array.of(2)));
  const [key] = Object.keys(kept); assert.ok(key); delete kept[key];
  assert.equal((await first).storeAccepted, true);
  assert.equal((await second).storeAccepted, false);
  assert.match(notes.join(' '), /keep.*open/i);
  assert.equal((await back.write(changed(Uint8Array.of(3)))).storeAccepted, true);
  assert.deepEqual(sent, [0,3]);
});

test('recovery ordering is shared by simultaneous shells of the same repo, not unrelated repos', async (t) => {
  const kept = journal(t);
  let fail = true; const calls: string[] = [];
  t.mock.method(store, 'put', async (repo: string, _path: string, bytes: Uint8Array) => {
    calls.push(repo + ':' + bytes[0]); if (repo === 'shared' && fail) throw new Error('refused'); return 1;
  });
  const a = new WriteBack('shared', 'shell-a', () => {});
  const b = new WriteBack('shared', 'shell-b', () => {});
  const other = new WriteBack('unrelated', 'shell-c', () => {});
  a.write(changed());
  await settled();
  // Another repo proceeds without touching the failed repo's bytes.
  assert.equal((await other.write(changed())).storeAccepted, true);
  assert.deepEqual(Object.values(kept).map(v => JSON.parse(v).repo), ['shared']);
  fail = false;
  assert.equal((await b.write(changed(new Uint8Array([2])))).storeAccepted, true);
  assert.deepEqual(calls, ['shared:1','unrelated:1','shared:1','shared:2']);
  assert.equal(Object.keys(kept).length, 0);
});

test('two shells serialize writes to the same repo before acknowledging their journals', async (t) => {
  const kept = journal(t);
  let release!: () => void;
  const gate = new Promise<void>((r) => { release = r; });
  const calls: number[] = [];
  t.mock.method(store, 'put', async (_repo: string, _path: string, bytes: Uint8Array) => {
    calls.push(bytes[0]);
    if (bytes[0] === 1) { await gate; throw new Error('late refusal'); }
    return 1;
  });
  const a = new WriteBack('concurrent', 'a', () => {});
  const b = new WriteBack('concurrent', 'b', () => {});
  a.write(changed(new Uint8Array([1])));
  b.write(changed(new Uint8Array([2])));
  await settled();
  assert.deepEqual(calls, [1]);
  release();
  await settled();
  assert.deepEqual(calls, [1], 'a later shell may not publish over its uncommitted predecessor');
  assert.equal(Object.keys(kept).length, 2);
  t.mock.method(store, 'put', async (_repo: string, _path: string, bytes: Uint8Array) => {calls.push(bytes[0]); return 1;});
  await writeLeftBack();
  assert.deepEqual(calls, [1, 1, 2]);
  assert.equal(Object.keys(kept).length, 0);
});

test('why excludes git metadata in both directions without imposing that policy on sods', async (t) => {
  journal(t);
  const hidden = ['.git/config', '.GIT/config', '.Git./x', '.git /x', 'git~1/hooks', '.g\u200cit/config', 'nested/.git/x'];
  const {source, tell} = told();
  const reached: string[] = [];
  const stop = mirror('policy', 'shell', (m) => reached.push(m.path), source);
  for (const path of [...hidden, '.gitignore', '.github/workflows/test.yml']) tell({repo: 'policy', path, what: 'file', text: 'x'});
  const written: string[] = [];
  t.mock.method(store, 'put', async (_r: string, path: string) => { written.push(path); return 1; });
  t.mock.method(store, 'mkdir', async (_r: string, path: string) => { written.push(path); });
  t.mock.method(store, 'remove', async (_r: string, path: string) => { written.push(path); });
  new WriteBack('policy', 'shell', () => {}).write({dirs: hidden, files: [...hidden, '.gitignore'].map((path) => ({path, bytes: new Uint8Array([1]), existed: false})), removed: hidden});
  await settled(); stop();
  assert.deepEqual(reached, ['.gitignore', '.github/workflows/test.yml']);
  assert.deepEqual(written, ['.gitignore']);
});

test('write receipt waits for a slow store and does not turn waiter timeout into consumption', async (t) => {
  journal(t);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  t.mock.method(store, 'put', async () => { await gate; return 1; });
  const receipt = new WriteBack('slow-receipt', 'shell', () => {}).write(changed());
  assert.equal(await Promise.race([receipt.then(() => 'completed'), new Promise(resolve => setTimeout(() => resolve('waiting'), 5))]), 'waiting');
  release();
  assert.deepEqual(await receipt, {storeAccepted: true, excluded: 0, skipped: [], journalCreated: true});
});

test('write receipt distinguishes excluded paths, failed store paths, and notification failure', async (t) => {
  journal(t);
  const notification = new Error('diagnostic failed');
  t.mock.method(store, 'put', async () => { throw new Error('store refused'); });
  const copy = new WriteBack('receipt-failure', 'shell', () => { throw notification; });
  const result = await copy.write({dirs: ['.git'], files: [{path: '.git/config', bytes: new Uint8Array([0]), existed: false}, ...changed().files], removed: []});
  assert.equal(result.storeAccepted, false); assert.equal(result.excluded, 2);
  assert.deepEqual(result.skipped, ['same.txt']); assert.equal(result.notificationFailure, notification);
  assert.equal(result.failure, undefined);
  // A diagnostic failure is not a failed predecessor that blocks later work.
  t.mock.method(store, 'put', async () => 1);
  assert.equal((await copy.write(changed())).storeAccepted, true);
});

test('unexpected partial failure and blocked successor return outcomes without rolling back the prefix', async (t) => {
  const kept = journal(t), calls: string[] = [], failure = new Error('synchronous sink failure');
  t.mock.method(store, 'put', (_repo: string, path: string) => {
    calls.push(path);
    if (path === 'second') throw failure;
    return Promise.resolve(1);
  });
  const copy = new WriteBack('receipt-prefix', 'shell', () => {});
  const first = copy.write({dirs: [], files: ['first', 'second', 'third'].map(path => ({path, bytes: new Uint8Array([1]), existed: false})), removed: []});
  const second = copy.write(changed());
  const results = await Promise.all([first, second]);
  assert.deepEqual(calls, ['first', 'second']);
  assert.ok(results.every(result => !result.storeAccepted && result.failure === failure));
  assert.equal(Object.keys(kept).length, 2);
  // A later write waits for both earlier journals, then proceeds after recovery.
  t.mock.method(store, 'put', async (_repo: string, path: string) => { calls.push(path); return 1; });
  assert.equal((await copy.write(changed())).storeAccepted, true);
  assert.deepEqual(calls, ['first', 'second', 'first', 'second', 'third', 'same.txt', 'same.txt']);
  assert.equal(Object.keys(kept).length, 0);
});

test('an over-budget replacement never becomes a deletion or partial tree in a journal', async t => {
  const kept = journal(t), touched: string[] = [];
  for (const name of ['replaceKind', 'put', 'mkdir', 'remove'] as const) {
    t.mock.method(store, name, async (_repo: string, path: string) => { touched.push(path); });
  }
  const bytes = new Uint8Array((32 << 20) + 1);
  const copy = new WriteBack('over-budget-kind', 'shell', () => {});
  const empty = new Uint8Array();
  const result = await copy.write({dirs: ['as-dir'], files: [
    {path: 'as-file', bytes, existed: false}, {path: 'as-dir/huge', bytes, existed: false},
    {path: 'as-dir/small', bytes: empty, existed: false}, {path: 'ordinary', bytes: empty, existed: false},
  ], removed: ['as-file', 'as-file/old', 'as-dir']});
  assert.equal(result.storeAccepted, false);
  assert.ok(result.skipped.includes('as-file') && result.skipped.includes('as-dir'));
  assert.deepEqual(touched, ['ordinary']);
  assert.deepEqual(Object.keys(kept), []);
});


test('journal replay order follows accepted edits when the wall clock goes backwards', async t => {
  const kept = journal(t);
  let now = Date.now(), release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  t.mock.method(Date, 'now', () => now);
  t.mock.method(store, 'put', async () => { await gate; return 1; });
  const copy = new WriteBack('clock-order', 'shell', () => {});
  const first = copy.write(changed(new Uint8Array([1])));
  now -= 5000;
  const second = copy.write(changed(new Uint8Array([2])));
  try {
    assert.deepEqual(Object.keys(kept).sort().map(key => atob(JSON.parse(kept[key]).files[0].b64).charCodeAt(0)), [1, 2]);
  } finally { release(); await Promise.all([first, second]); }
});

test('malformed recovery data is reported and the only journal copy remains unchanged', async t => {
  const kept = journal(t), key = 'why.os.writeback.legacy';
  kept[key] = 'not a complete journal';
  await assert.rejects(writeLeftBack(), /Unrecognized Prompt recovery/);
  assert.equal(kept[key], 'not a complete journal');
  delete kept[key];
  await assert.doesNotReject(writeLeftBack());
});
