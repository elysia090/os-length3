import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Description, FdTable, File, O} from '../files.ts';

test('a file is its caller\'s bytes until it is written, and zeros where a write left a gap', () => {
  const given = Uint8Array.of(1, 2, 3), file = new File(given);
  file.write(5, Uint8Array.of(9));
  assert.deepEqual([...file.bytes()], [1, 2, 3, 0, 0, 9]);
  file.write(0, Uint8Array.of(7));
  assert.deepEqual([...given], [1, 2, 3]);
  assert.deepEqual([...file.read(4, 100)], [0, 9]);
  assert.equal(file.read(100, 1).length, 0);
  file.bytes().fill(0);
  assert.equal(file.read(0, 1)[0], 7);
});

test('written to its end a piece at a time, a file is copied about twice over, not once a piece', () => {
  const file = new File(), piece = new Uint8Array(10).fill(1), set = Uint8Array.prototype.set;
  let copied = 0;
  Uint8Array.prototype.set = function (from, at) { copied += from.length; return set.call(this, from, at); };
  try { for (let i = 0; i < 100_000; i++) file.write(file.size, piece); } finally { Uint8Array.prototype.set = set; }
  assert.equal(file.size, 1_000_000);
  assert.ok(copied < 4_000_000, `${copied} bytes copied`);
});

test('a length no array has is refused, and the file stays as it was', () => {
  const file = new File(Uint8Array.of(1));
  assert.throws(() => file.write(2 ** 31, Uint8Array.of(1)), {errno: 27});
  assert.deepEqual([...file.bytes()], [1]);
});

test('a program has its own descriptors of the same descriptions', () => {
  const lent = new FdTable().set(0, new Description(new File())).set(3, new Description(new File(), O.RDWR), {cloexec: true});
  const own = lent.inherited();
  assert.equal(own.get(0), lent.get(0));
  assert.equal(own.get(3), undefined);
  own.close(0);
  assert.ok(lent.get(0));
  assert.throws(() => own.duplicate(0, 1), {errno: 9});
  assert.throws(() => own.set(1024, new Description(new File())), {errno: 9});
});
