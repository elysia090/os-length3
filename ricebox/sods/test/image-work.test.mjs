import assert from 'node:assert/strict';
import {test} from 'node:test';
import {attach} from '../src/engine.mjs';
import {recordWork, recordCompilation, workTotals} from '../src/work.mjs';

function owner(linked) {
  const values = Array.from({length: 47}, (_, i) => BigInt(i));
  const reads = [];
  const engine = attach({
    __indirect_function_table: new WebAssembly.Table({initial: 0, element: 'anyfunc'}),
    sods_clock() {},
    sods_linked_entries: linked ? () => 1 : undefined,
    sods_work(i) { reads.push(i); return values[i]; },
  });
  return {engine, values, reads};
}

test('Image projection preserves the linked, ordinary and older counter sources', () => {
  for (const [linked, dynamic] of [[true, true], [true, false], [false, true]]) {
    const {engine, reads} = owner(linked);
    const work = workTotals(), record = recordWork(work, engine, dynamic);
    record();
    const decoded = linked && dynamic ? 46 : 2;
    assert.deepEqual(work, {requests: 25, units: 20, decoded, emitted: 24, compiled: 0, links: 22});
    assert.deepEqual(reads.sort((a, b) => a - b), [20, 22, 24, 25, decoded].sort((a, b) => a - b));
    const full = engine.work();
    assert.equal(Object.keys(full).length, 28);
    assert.equal(full.decoded, 2n);
    assert.equal(full.regionBindings, 22n);
  }
});

test('failed observations neither publish a partial delta nor advance this owner', () => {
  const a = owner(true), b = owner(false), work = workTotals();
  const first = recordWork(work, a.engine, true), peer = recordWork(work, b.engine);
  first();
  a.values[25] += 1n;
  a.values[22] -= 1n;
  assert.throws(first, /moved backwards/);
  assert.equal(work.requests, 25);
  a.values[22] = BigInt(Number.MAX_SAFE_INTEGER) + 1n;
  assert.throws(first, /exact integer capacity/);
  assert.equal(work.requests, 25);
  peer();
  recordCompilation(work);
  a.values[22] = 23n;
  first();
  peer();
  assert.deepEqual(work, {requests: 51, units: 40, decoded: 48, emitted: 48, compiled: 1, links: 45});
});

test('a reentrant read of the live totals does not count the same delta twice', () => {
  const {engine, values} = owner(false);
  values.fill(0n);
  values[2] = 1n;
  const work = workTotals(), record = recordWork(work, engine);
  let decoded = 0, observed = false;
  Object.defineProperty(work, 'decoded', {
    get() {
      if (!observed) { observed = true; record(); }
      return decoded;
    },
    set(value) { decoded = value; },
  });
  record();
  assert.equal(work.decoded, 1);
});
