import assert from 'node:assert/strict';
import {test} from 'node:test';
import {madeBy, packMain, packMore, unpackMore} from '../translation-cache.ts';

const hex = (parts: Uint8Array[]) => Buffer.concat(parts).toString('hex');
const body = (value: string) => Uint8Array.from(Buffer.from(value, 'hex'));

test('cache identity includes the producer and shared-memory mode', () => {
  const digest = '0123456789abcdef0123456789abcdef';
  assert.equal(madeBy(digest, true), '0123456789abcdef-s');
  assert.equal(madeBy(digest, false), '0123456789abcdef-u');
});

test('L3T1 distinguishes embedded segments, no segments, and detached segments', () => {
  const wasm = body('0061736d01000000'), seg = body('a1b2c3');
  assert.equal(hex(packMain(wasm, null)), '4c335431ffffffff000000080061736d01000000');
  assert.equal(hex(packMain(wasm, [])), '4c33543100000000000000080061736d01000000');
  const parts = packMain(wasm, [{offset: 0x01020304, bytes: seg}]);
  assert.equal(hex(parts), '4c335431000000010102030400000003a1b2c3000000080061736d01000000');
  assert.equal(parts[2], seg);
  assert.equal(parts.at(-1), wasm);
});

test('L3M1 preserves unsigned slots, record order, and offset views', () => {
  const records = [{base: 2, bytes: body('a3')}, {base: 0xfedcba98, bytes: body('b4c5')}];
  const wire = '4c334d31000000020000000200000001a3fedcba9800000002b4c5';
  assert.equal(hex(packMore([])), '4c334d3100000000');
  assert.equal(hex(packMore(records)), wire);
  const view = body('aa' + wire + 'bb').subarray(1, -1);
  const got = unpackMore(view);
  assert.deepEqual(got, records);
  view.fill(0);
  assert.deepEqual(got, records);
  assert.deepEqual(unpackMore(body('4c335431ffffffff')), []);
});
