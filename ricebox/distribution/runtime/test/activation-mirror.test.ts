import assert from 'node:assert/strict';
import {test} from 'node:test';
import {ActivationMirror, type MirrorPut} from '../activation-mirror.ts';
import {Vfs, Mirror} from '../../../sods/runtime/linux.ts';

const make = (path: string, what: MirrorPut['what']): MirrorPut => ({type: 'put', path, what});
const out = new TextDecoder(), before = new TextEncoder();
const base = '/root/project';

test('one generation installs ordered startup puts before taking one unreported Mirror baseline', () => {
  const vfs = new Vfs();
  vfs.writeFile(base + '/old/text', 'before capture');
  const q = new ActivationMirror(), observed: string[] = [];
  q.offer(make('old/text',before.encode('during acquisition')));
  q.offer(make('old',null));
  q.offer(make('other', 'dir'));
  function *arrivals() {
    for (const put of q.drain(() => {})) {
      observed.push(put.path);
      if (put.path === 'other') q.offer(make('old/text', before.encode('after reentrant event')));
      yield put;
    }
  }
  let captures = 0;
  class Counted extends Mirror {
    override now(): ReturnType<Mirror['now']> { captures++; return super.now(); }
  }
  const mirror = new Counted(vfs, base, arrivals());
  assert.equal(captures,1);
  assert.deepEqual(observed, ['old/text', 'old', 'other', 'old/text']);
  assert.equal(out.decode(vfs.readFile(base + '/old/text')), 'after reentrant event');
  assert.equal(mirror.changes(), null);
  assert.throws(() => q.offer(make('stale', null)), /closed/);
});

test('bounds clear the whole unstarted journal, and retirement never drains into another owner', () => {
  const tooMany = new ActivationMirror(1,99);
  tooMany.offer(make('a', 'dir'));
  assert.throws(() => tooMany.offer(make('b','dir')), /Too many/);
  assert.throws(() => [...tooMany.drain(() => {})], /closed/);
  const tooBig = new ActivationMirror(5,6);
  assert.throws(() => tooBig.offer(make('x',Uint8Array.of(0,0,0,0,0))), /Too many/);
  const retired = new ActivationMirror(), fresh = new ActivationMirror();
  retired.offer(make('one', 'dir'));
  retired.offer(make('two', 'dir'));
  const seen: string[] = [];
  assert.throws(() => { for (const put of retired.drain(() => {})) { seen.push(put.path); retired.close(); } }, /retired/);
  fresh.offer(make('fresh','dir'));
  for (const put of fresh.drain(() => {})) seen.push(put.path);
  assert.deepEqual(seen,['one','fresh']);
});

test('only the admitted byte window and the receiver-owned fixed message survive the wait', () => {
  const q = new ActivationMirror(4, 16), whole = Uint8Array.of(4,5), borrowed = new Uint8Array(128);
  borrowed.set([6,7], 70);
  const shared = new Uint8Array(new SharedArrayBuffer(2)); shared.set([8,9]);
  q.offer(make('a',whole)); q.offer(make('b',borrowed.subarray(70,72))); q.offer(make('c',shared));
  borrowed.fill(0); shared.fill(0);
  const reader=q.drain(() => {}), a=reader.next();
  assert.equal(a.value?.what, whole);
  assert.throws(() => q.drain(() => {}).next(), /already has a reader/);
  const rest=[...reader].map(item => item.what as Uint8Array);
  assert.deepEqual(rest.map(a => [...a]), [[6,7],[8,9]]);
  assert.deepEqual(rest.map(a => a.buffer.byteLength), [2,2]);
  assert.throws(() => q.offer(make('d','dir')), /closed/);
});

test('a failed initial apply publishes no mirror and its journal cannot run again', () => {
  const vfs = new Vfs(), q = new ActivationMirror();
  q.offer(make('clash', before.encode('first')));
  q.offer(make('clash/child', before.encode('not possible')));
  assert.throws(() => new Mirror(vfs, base, q.drain(() => {})));
  // Not a filesystem transaction: the first write exists only in this discarded generation.
  assert.equal(out.decode(vfs.readFile(base + '/clash')), 'first');
  assert.throws(() => [...q.drain(() => {})], /closed/);
  const fresh = new Vfs(), next = new Mirror(fresh, base);
  assert.throws(() => fresh.readFile(base + '/clash'));
  assert.equal(next.changes(), null);
});
