import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {learningCache} from '../src/learning.mjs';

const compiler = await WebAssembly.compile(await readFile(process.env.SODS_WASM));
const [section] = WebAssembly.Module.customSections(compiler, 'sods.directory');
const directory = await WebAssembly.compile(section);

test('distinct binary receipts retain distinct identities even with identical native code', async () => {
  const cache = learningCache(() => new WebAssembly.Instance(directory).exports);
  const code = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
  const reserve = bytes => cache.compile(bytes, code, input => WebAssembly.compile(input));
  const backing = new Uint8Array(65536 + 17);
  const receipt = backing.subarray(17);
  for (let i = 0; i < receipt.length; ++i) receipt[i] = i;
  receipt.set(new TextEncoder().encode('SDLEARN1'));
  receipt[8] = 1;

  const first = await reserve(receipt);
  assert.ok(first.id > 0);
  const ids = new Set([first.id]);
  for (const at of [127, 128, 129, 255, 256, 4095, 4096, 4097, 65535]) {
    receipt[at] ^= 1;
    const changed = await reserve(receipt);
    assert.equal(changed.module, first.module);
    assert.ok(changed.id > 0 && !ids.has(changed.id));
    ids.add(changed.id);
    receipt[at] ^= 1;
    assert.equal((await reserve(receipt.slice())).id, first.id);
  }
  assert.equal(cache.stats().plans, ids.size);
  const oversized = new Uint8Array(131073);
  oversized.set(receipt);
  assert.equal((await reserve(oversized)).id, 0);
  assert.equal(cache.stats().plans, ids.size);
});
