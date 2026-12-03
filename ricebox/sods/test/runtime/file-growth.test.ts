import assert from 'node:assert/strict';
import {test} from 'node:test';
import {E, FILE_MOST, File, FsError, Memfd} from '../../runtime/linux/fs.ts';

// Scope the allocation observer to the synchronous call. No production hook,
// large allocations, artificial memory limit or clock is needed.
function allocations(onNew: (arg: unknown) => void, run: () => void) {
  const Bytes = Uint8Array;
  try {
    globalThis.Uint8Array = new Proxy(Bytes, {construct(target, args, ctor) {
      onNew(args[0]); return Reflect.construct(target, args, ctor);
    }});
    run();
  } finally { globalThis.Uint8Array = Bytes; }
}
const refused = (n: number) => (e: unknown) => e instanceof FsError && e.errno === n;

test('retained growth copies only the logical prefix, directly into its final backing', () => {
  const Bytes = Uint8Array, set = Bytes.prototype.set;
  // The spare capacity is externally writable but is not part of the file.
  const f = new File(); f.write(0, Uint8Array.of(1, 7, 9)); f.data.fill(253, 3);
  const old = f.share(), buffers: number[] = [], copies: number[] = [];
  try {
    Bytes.prototype.set = function(source, at) {
      copies.push(source.length); return set.call(this, source, at);
    };
    allocations(arg => {
      if (typeof arg === 'number') buffers.push(arg);
      else if (arg instanceof Bytes) { buffers.push(arg.length); copies.push(arg.length); }
    }, () => f.truncate(9));
  } finally { Bytes.prototype.set = set; }
  assert.deepEqual(buffers, [9]); assert.deepEqual(copies, [3]);
  assert.deepEqual([...f.data], [1, 7, 9, 0, 0, 0, 0, 0, 0]);
  old[0] = 42; f.data[1] = 33;
  assert.deepEqual([...old], [42, 7, 9]); assert.equal(f.data[0], 1);
});

test('failed growth preserves file and map visibility, and the established ownership failure order', () => {
  const Bytes = Uint8Array, was = 37, requested = 83;
  for (const cannotDetach of [false, true]) {
    const backing = new Bytes(was).fill(13), f = new File(backing), old = f.share();
    const version = f.version, time = f.mtime, oom = new RangeError('test allocation refused');
    const trace: string[] = [];
    let publications = 0;
    const map = {offset: 0, length: requested, publish() { publications++; }};
    f.mapReadOnly(map);
    allocations(arg => {
      if (arg === requested) { trace.push('final'); throw oom; }
      if (arg instanceof Bytes && arg.length === was) { trace.push('detach'); if (cannotDetach) throw oom; }
    }, () => assert.throws(() => f.truncate(requested), cannotDetach ? e => e === oom : refused(E.NOSPC)));
    assert.ok(trace.includes('detach')); if (!cannotDetach) assert.ok(trace.includes('final'));
    assert.equal(f.size, was); assert.equal(f.version, version); assert.equal(f.mtime, time);
    assert.equal(publications, 0); assert.deepEqual(f.data, old);
    assert.equal(f.shared, cannotDetach);
    assert.equal(f.data.buffer === old.buffer, cannotDetach);
    // A later accepted write must not mutate the retained snapshot in either case.
    f.write(0, Bytes.of(99)); assert.equal(old[0], 13); assert.equal(f.data[0], 99);
    assert.equal(publications, 1);
  }
});

test('refused lengths and size seals precede backing allocation and mapping publication', () => {
  const f = new Memfd(true); f.write(0, Uint8Array.of(5)); f.addSeals(4);
  const old = f.share(), version = f.version;
  let publications = 0, attempted = 0;
  f.mapReadOnly({offset: 0, length: 2, publish() { publications++; }});
  allocations(() => { attempted++; }, () => {
    assert.throws(() => f.truncate(-1), refused(E.INVAL));
    assert.throws(() => f.truncate(FILE_MOST + 1), refused(E.FBIG));
    assert.throws(() => f.truncate(2), refused(E.PERM));
  });
  assert.equal(attempted, 0); assert.equal(publications, 0);
  assert.equal(f.size, 1); assert.equal(f.version, version); assert.equal(f.data.buffer, old.buffer);
});
