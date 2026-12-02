import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Kernel, Process} from '../../runtime/linux/process.ts';
import {File, Memfd, counted} from '../../runtime/linux/fs.ts';
import {Description} from '../../runtime/linux/fd.ts';
import {Made} from '../../runtime/linux/made.ts';

const AT = 0x1000, DATA = 0x2000, END = 0x10000;
const INVALID = 0xffff_ffff_ffff_ffffn;
const enc = new TextEncoder(), dec = new TextDecoder();
const string = (file: File) => dec.decode(file.bytes());

function guest(shared = false): Process {
  const kernel = new Kernel({translate() { throw new Error('unused'); }, console: {write() {}, read: () => null}});
  const p = new Process(kernel, null);
  p.memory = Object.assign(new WebAssembly.Memory({initial: 1, maximum: 1, shared}),
    {users: 1, written: [], keeps: false, imageOf: null});
  p.pid = p.pgid = p.sid = 1;
  kernel.procs.set(1, p);
  const t = kernel.newTask(p);
  p.tasks.add(t); p.task = t;
  return p;
}
const call = (p: Process, n: number, ...args: (number | bigint)[]) =>
  p.syscall(BigInt(n), ...([...args, 0, 0, 0, 0, 0, 0].slice(0, 6).map(BigInt) as [bigint, bigint, bigint, bigint, bigint, bigint]));
function pair(p: Process, a: number | bigint, l: number | bigint, b: number | bigint, m: number | bigint, at = AT): number {
  p.view.setBigUint64(at, BigInt(a), true); p.view.setBigInt64(at + 8, BigInt(l), true);
  p.view.setBigUint64(at + 16, BigInt(b), true); p.view.setBigInt64(at + 24, BigInt(m), true);
  return at;
}
function opened(p: Process, f: File, flags = 2): [number, Description] {
  const d = new Description('file', {flags, node: f});
  return [p.fds.install(d), d];
}
/** Observe the actual buffer handed to File.write without affecting the copy. */
function observed<T>(p: Process, f: File, run: (copies: {borrowed: boolean; bytes: number}[]) => T): T {
  const writes: {borrowed: boolean; bytes: number}[] = [], original = File.prototype.write;
  File.prototype.write = function(at, src) {
    if (this === f) writes.push({borrowed: src.buffer === p.bytes.buffer, bytes: src.length});
    return original.call(this, at, src);
  };
  try { return run(writes); }
  finally { File.prototype.write = original; }
}

test('resident writev borrows one lane, publishes one final write and advances the shared offset once', () => {
  const p = guest(), f = new File(enc.encode('start')), [fd, d] = opened(p, f, 2 | 0x400);
  const other = Number(call(p, 32, fd));
  assert.equal(p.fds.get(other), d);
  assert.equal(call(p, 8, fd, 1, 0), 1n);
  p.bytes.set(enc.encode('ab'), DATA);
  pair(p, DATA, 2, INVALID, 0);
  const rev = f.version, changes = counted.changes, cursor = d.offsetRevision;
  observed(p, f, copies => {
    assert.equal(call(p, 20, other, AT, 2), 2n);
    assert.deepEqual(copies, [{borrowed: true, bytes: 2}]);
  });
  assert.equal(string(f), 'startab'); assert.equal(d.offset, 7); assert.notEqual(d.offsetRevision, cursor);
  assert.equal(counted.changes - changes, 1); assert.equal(f.version - rev, 1);
  // The empty lane can also precede the nonempty one. An unpositioned write
  // uses the current description, not an independently acquired position.
  d.flags &= ~0x400;
  assert.equal(call(p, 8, other, 1, 0), 1n);
  observed(p, f, copies => {
    assert.equal(call(p, 20, fd, pair(p, INVALID, 0, DATA, 2), 2), 2n);
    assert.deepEqual(copies, [{borrowed: true, bytes: 2}]);
  });
  assert.equal(string(f), 'sabrtab'); assert.equal(d.offset, 3);
});

test('both writev descriptors are decoded before writing; first fault and a valid-prefix short write keep their ordering', () => {
  const p = guest(), f = new File(enc.encode('start')), [fd, d] = opened(p, f);
  p.bytes.set(enc.encode('ab'), END - 2);
  const rev = f.version, changes = counted.changes, cursor = d.offsetRevision;
  observed(p, f, copies => {
    assert.equal(call(p, 20, fd, pair(p, END - 2, 2, INVALID, -1), 2), -22n);
    const edge = END - 16;
    p.view.setBigUint64(edge, BigInt(DATA), true); p.view.setBigInt64(edge + 8, 2n, true);
    assert.equal(call(p, 20, fd, edge, 2), -14n);
    assert.equal(call(p, 20, fd, pair(p, END, 3, INVALID, 0), 2), -14n);
    assert.deepEqual(copies, []); assert.equal(f.version, rev);
    assert.equal(counted.changes, changes); assert.equal(d.offsetRevision, cursor);
    assert.equal(string(f), 'start');
    p.bytes.set(enc.encode('ab'), END - 2);
    assert.equal(call(p, 20, fd, pair(p, END - 2, 50, INVALID, 0), 2), 2n);
    assert.deepEqual(copies, [{borrowed: true, bytes: 2}]);
  });
  assert.equal(string(f), 'abart'); assert.equal(d.offset, 2);
  assert.equal(counted.changes - changes, 1); assert.equal(f.version - rev, 1);
});

test('writev can source the iovec table itself without changing its bytes', () => {
  const p = guest(), f = new File(), [fd] = opened(p, f);
  pair(p, AT + 8, 16, INVALID, 0);
  const before = p.bytes.slice(AT, AT + 32);
  observed(p, f, copies => {
    assert.equal(call(p, 20, fd, AT, 2), 16n);
    assert.deepEqual(copies, [{borrowed: true, bytes: 16}]);
  });
  assert.deepEqual(p.bytes.slice(AT, AT + 32), before);
  assert.deepEqual(f.bytes(), before.slice(8, 24));
});

test('positional, multiple-live-vector, and special-descriptor semantics still use their own paths', () => {
  const p = guest(), f = new File(enc.encode('start')), [fd, d] = opened(p, f);
  p.bytes.set(enc.encode('ab'), DATA);
  observed(p, f, copies => {
    assert.equal(call(p, 296, fd, pair(p, DATA, 2, INVALID, 0), 2, 1), 2n);
    assert.equal(d.offset, 0); assert.equal(string(f), 'sabrt');
    assert.equal(call(p, 20, fd, pair(p, DATA, 1, DATA + 1, 1), 2), 2n);
    assert.equal(d.offset, 2); assert.equal(string(f), 'abbrt');
    assert.deepEqual(copies, [{borrowed: false, bytes: 2}, {borrowed: false, bytes: 2}]);
  });
  const m = new Memfd(false), [memfd] = opened(p, m);
  observed(p, m, copies => {
    assert.equal(call(p, 20, memfd, pair(p, DATA, 2, INVALID, 0), 2), 2n);
    assert.deepEqual(copies, [{borrowed: false, bytes: 2}]); assert.equal(string(m), 'ab');
  });
  const [ro, readonly] = opened(p, new File(enc.encode('ro')), 0);
  assert.equal(call(p, 20, ro, AT, 2), -9n); assert.equal(readonly.offset, 0);
});

test('lazy loader may change guest payload; resident retained and mapped files do not borrow', () => {
  const p = guest(), f = new File(new Uint8Array(0), 0o644, () => {
    p.bytes.set(enc.encode('xx'), DATA);
    return enc.encode('start');
  });
  const [fd] = opened(p, f);
  p.bytes.set(enc.encode('ab'), DATA);
  pair(p, DATA, 2, INVALID, 0);
  observed(p, f, copies => {
    assert.equal(call(p, 20, fd, AT, 2), 2n);
    assert.deepEqual(copies, [{borrowed: false, bytes: 2}]);
    assert.equal(string(f), 'abart');
    assert.equal(dec.decode(p.bytes.subarray(DATA, DATA + 2)), 'xx');
  });
  const t = new File(enc.encode('start')), retained = t.share(), [td] = opened(p, t);
  observed(p, t, copies => {
    assert.equal(call(p, 20, td, AT, 2), 2n);
    assert.deepEqual(copies, [{borrowed: false, bytes: 2}]);
    assert.equal(dec.decode(retained), 'start'); assert.equal(string(t), 'xxart');
  });
  const m = new File(enc.encode('start')), [md] = opened(p, m), publications: unknown[] = [];
  m.mapReadOnly({offset: 0, length: 5, publish(start, end, data, size) {
    publications.push([start, end, dec.decode(data), size]);
  }});
  observed(p, m, copies => {
    assert.equal(call(p, 20, md, AT, 2), 2n);
    assert.deepEqual(copies, [{borrowed: false, bytes: 2}]);
    assert.deepEqual(publications, [[0, 2, 'xx', 5]]);
  });
});

test('guest-buffer aliases and shared-backed views cannot enter the loan', () => {
  const p = guest();
  p.bytes.set(enc.encode('abcdef'), DATA);
  const f = new File(p.bytes.subarray(DATA, DATA + 6)), [fd, d] = opened(p, f);
  d.offset = 1;
  observed(p, f, copies => {
    assert.equal(call(p, 20, fd, pair(p, DATA, 3, INVALID, 0), 2), 3n);
    assert.deepEqual(copies, [{borrowed: false, bytes: 3}]);
    assert.equal(string(f), 'aabcef');
  });
  const s = guest(true), t = new File(enc.encode('start')), [sh] = opened(s, t);
  s.bytes.set(enc.encode('ab'), DATA);
  observed(s, t, copies => {
    assert.equal(call(s, 20, sh, pair(s, DATA, 2, INVALID, 0), 2), 2n);
    assert.deepEqual(copies, [{borrowed: false, bytes: 2}]);
    assert.equal(string(t), 'abart');
  });
});


test('delegated proc-style snapshots are not ordinary resident File writes', () => {
  const p = guest(), given: string[] = [];
  const special = new Made(() => 'status', 0o644, value => {
    given.push(value);
    p.bytes[DATA] = 0;
  }).snapshot();
  const [fd, d] = opened(p, special);
  special.canBorrowWriteBytes = () => { throw new Error('delegated snapshot admitted as ordinary file'); };
  p.bytes.set(enc.encode('ab'), DATA);
  const rev = special.version, changes = counted.changes;
  assert.equal(call(p, 20, fd, pair(p, DATA, 2, INVALID, 0), 2), 2n);
  assert.deepEqual(given, ['ab']);
  assert.equal(string(special), 'status'); assert.equal(d.offset, 0);
  assert.equal(special.version, rev); assert.equal(counted.changes, changes);
});

test('two-entry writev imports the full table before file effects on fixed memory', () => {
  const p = guest(), f = new File(), [fd] = opened(p, f);
  const v = p.view, words: number[] = [];
  const length = v.getBigInt64.bind(v), base = v.getBigUint64.bind(v);
  v.getBigInt64 = (at, little) => { words.push(at - AT); return length(at, little); };
  v.getBigUint64 = (at, little) => { words.push(at - AT); return base(at, little); };
  const probes = (result: bigint, expected: number[]) => {
    assert.equal(call(p, 20, fd, AT, 2), result);
    assert.deepEqual(words.splice(0), expected);
  };
  p.bytes.set(enc.encode('xy'), END - 2);
  pair(p, END - 2, 1, 1, 0); probes(1n, [8, 0, 24, 16]);
  pair(p, 1, 0, END - 1, 1); probes(1n, [8, 0, 24, 16]);
  pair(p, END - 2, 1, END - 1, 1); probes(2n, [8, 0, 24, 16]);
  const changes = counted.changes, rev = f.version;
  pair(p, 1, 0, 1, 0); probes(0n, [8, 0, 24, 16]);
  assert.equal(f.version, rev + 1); assert.equal(counted.changes, changes + 1);
  pair(p, END - 2, 0x7fff_f007, 1, 2); probes(2n, [8, 0, 24, 16]);
  pair(p, END - 2, 0x7fff_f007, 1, -1); probes(-22n, [8, 0, 24]);
  assert.equal(string(f), 'xyxyxy');
});

test('writev preserves table fault ordering and still checks the file on empty writes', () => {
  const p = guest(), f = new File(), [fd, d] = opened(p, f), [path] = opened(p, f, 0x20_0000);
  const rev = f.version, cursor = d.offsetRevision;
  p.view.setBigInt64(0, 0n, true);
  assert.equal(call(p, 20, fd, -8, 2), -14n); // L0 exists but B0 is before the table.
  p.view.setBigInt64(0, -1n, true);
  assert.equal(call(p, 20, fd, -8, 2), -22n);
  p.view.setBigInt64(END - 8, -1n, true); // L0 fails before absent L1.
  assert.equal(call(p, 20, fd, END - 16, 2), -22n);
  p.view.setBigInt64(END - 8, 0n, true);
  assert.equal(call(p, 20, fd, END - 16, 2), -14n);
  assert.equal(call(p, 20, path, pair(p, 1, 0, 1, 0), 2), -9n);
  assert.equal(f.version, rev); assert.equal(d.offsetRevision, cursor);
});

test('a loader invalidating guest memory still retires a pending two-entry writev', () => {
  const p = guest(), f = new File(new Uint8Array(), 0o644, () => {
    p.memory!.grow(0);
    return enc.encode('original');
  });
  const [fd, d] = opened(p, f), rev = f.version, cursor = d.offsetRevision;
  p.bytes.set(enc.encode('x'), DATA);
  assert.throws(() => call(p, 20, fd, pair(p, DATA, 1, 1, 0), 2),
    /lost its process, memory or offset identity/);
  assert.equal(string(f), 'original'); assert.equal(f.version, rev); assert.equal(d.offsetRevision, cursor);
});
