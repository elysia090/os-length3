import assert from 'node:assert/strict';
import {test} from 'node:test';
import {DirOrder} from '../../runtime/linux/dir-order.ts';
import {Dir, File} from '../../runtime/linux/fs.ts';
import {Listing} from '../../runtime/linux/made.ts';
import {Kernel, Process} from '../../runtime/linux/process.ts';

function guest(dir: Dir = new Dir()) {
  const kernel = new Kernel({translate() { throw new Error('unused'); }, console: {write() {}, read: () => new Uint8Array(0)}});
  kernel.vfs.root.entries.set('d', dir);
  const p = new Process(kernel, null);
  p.memory = Object.assign(new WebAssembly.Memory({initial: 1}), {users: 1, written: [], keeps: false, imageOf: null});
  p.pid = p.pgid = p.sid = 1; kernel.procs.set(1, p);
  const task = kernel.newTask(p); p.tasks.add(task); p.task = task; kernel.tasks.set(task.tid, task);
  const call = (no: number, a = 0, b = 0, c = 0) => Number(p.syscall(BigInt(no), BigInt(a), BigInt(b), BigInt(c), 0n, 0n, 0n));
  p.bytes.set(new TextEncoder().encode('/d\0'), 4096);
  const open = () => { const fd = call(2, 4096, 0x10000); assert.ok(fd >= 0); return fd; };
  const decoder = new TextDecoder();
  const read = (fd: number, size = 32, addr = 8192): {name: string; inode: bigint}[] => {
    const bytes = call(217, fd, addr, size); assert.ok(bytes >= 0, String(bytes));
    const rows = [];
    for (let pos = addr; pos < addr + bytes;) {
      const len = p.view.getUint16(pos + 16, true);
      assert.ok(len >= 24);
      const raw = p.bytes.subarray(pos + 19, pos + len);
      rows.push({name: decoder.decode(raw.subarray(0, raw.indexOf(0))), inode: p.view.getBigUint64(pos, true)});
      pos += len;
    }
    return rows;
  };
  return {dir, call, read, open};
}
const file = () => new File(new Uint8Array(0));

test('getdents never rebuilds ordinary names during page-by-page removals, rewind or a separate open', () => {
  const {dir, call, read, open} = guest();
  let scanned = 0;
  const keys = dir.entries.keys.bind(dir.entries);
  dir.entries.keys = function* () {
    for (const key of keys()) { scanned++; yield key; }
  } as Map<string, File>['keys'];
  const expected = Array.from({length: 1024}, (_, n) => `file${String(n).padStart(4, '0')}`);
  for (const name of [...expected].reverse()) dir.entries.set(name, file());
  const f = open();
  assert.equal(read(f)[0].name, '.');
  assert.equal(read(f)[0].name, '..');
  for (const name of expected) {
    assert.equal(read(f)[0].name, name);
    assert.ok(dir.entries.delete(name));
  }
  assert.deepEqual(read(f), []);
  assert.equal(scanned, 1024);
  dir.entries.set('new', file());
  assert.equal(call(8, f, 0, 0), 0);
  assert.deepEqual(read(f, 4096).map(x => x.name), ['.', '..', 'new']);
  assert.deepEqual(read(open(), 4096).map(x => x.name), ['.', '..', 'new']);
  assert.equal(scanned, 1024);
});

test('getdents keeps a name cursor across insertions, rename, replacement and a dup', () => {
  const {dir, call, read, open} = guest();
  for (const name of ['z', 'b', 'd']) dir.entries.set(name, file());
  const fd = open();
  assert.deepEqual([read(fd)[0].name, read(fd)[0].name, read(fd)[0].name], ['.', '..', 'b']);
  const copy = call(32, fd);
  assert.ok(copy >= 0);
  dir.entries.set('a', file());  // Before the cursor, only a rewind should see it.
  dir.entries.delete('b');  // Removing the last name does not move the cursor.
  const renamed = dir.entries.get('d')!;
  dir.entries.set('c', renamed);
  dir.entries.delete('d');
  const replaced = file();
  dir.entries.set('z', replaced);
  assert.equal(call(217, copy, 8192, 8), -22);
  assert.equal(read(copy)[0].name, 'c');
  assert.deepEqual(read(fd), [{name: 'z', inode: BigInt(replaced.ino)}]);
  assert.deepEqual(read(copy), []);
  assert.equal(call(8, copy, 0, 0), 0);
  assert.deepEqual(read(fd, 4096).map(x => x.name), ['.', '..', 'a', 'c', 'z']);
  dir.entries.clear();
  assert.deepEqual(read(open(), 4096).map(x => x.name), ['.', '..']);
});

test('virtual directories continue to observe fresh names', () => {
  let rows = new Map([['z', file()], ['b', file()]]);
  const {read, open} = guest(new Listing(() => rows));
  const fd = open();
  assert.deepEqual([read(fd)[0].name, read(fd)[0].name, read(fd)[0].name], ['.', '..', 'b']);
  rows = new Map([['a', file()], ['c', file()]]);
  assert.deepEqual(read(fd, 4096).map(x => x.name), ['c']);
});

test('ordered name index matches a live sorted-set oracle and retains earlier cursors', () => {
  const set = new Set(['z', '😀', 'é', 'e\u0301', 'あ', '']);
  const order = new DirOrder([...set]);
  let seed = 333;
  const rng = () => seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
  for (let i = 0; i < 4096; i++) {
    const k = String(rng() % 1000) + (rng() % 7 ? '' : 'é');
    const lower = i % 4 ? String(rng() % 1000) : undefined;
    const want = [...set].sort().filter(k => lower === undefined || k > lower);
    const cursor = order.after(lower);
    if ((rng() >>> 30) < 2) { order.insert(k); set.add(k); }
    else { order.remove(k); set.delete(k); }
    assert.deepEqual([...cursor], want);
  }
});
