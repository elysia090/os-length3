import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {open, openDirect, openFixed, run} from '../src/index.mjs';

const compiler = await readFile(process.env.SODS_WASM);
const translate = await open(compiler), fixed = await openFixed(compiler);
const direct = await openDirect(compiler);
const end = (1n << 47n) - 4096n;
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const silent = () => assert.fail('this guest writes nothing');

// Two PT_LOADs, with file contents disjoint from the program headers. The
// second one's zero-filled tail ends exactly at the default user limit.
function image({pie = false, size = 4096n, flags = 6, data = 1n} = {}) {
  const base = pie ? 0n : end - 8192n;
  const b = Buffer.alloc(8192 + Number(data));
  b.set([0x7f, 69, 76, 70, 2, 1, 1]);
  b.writeUInt16LE(pie ? 3 : 2, 16);
  b.writeUInt16LE(62, 18);
  b.writeUInt32LE(1, 20);
  b.writeBigUInt64LE(base, 24);
  b.writeBigUInt64LE(64n, 32);
  b.writeUInt16LE(64, 52);
  b.writeUInt16LE(56, 54);
  b.writeUInt16LE(2, 56);
  function load(at, access, offset, address, file, memory) {
    b.writeUInt32LE(1, at);
    b.writeUInt32LE(access, at + 4);
    b.writeBigUInt64LE(offset, at + 8);
    b.writeBigUInt64LE(address, at + 16);
    b.writeBigUInt64LE(file, at + 32);
    b.writeBigUInt64LE(memory, at + 40);
    b.writeBigUInt64LE(4096n, at + 48);
  }
  load(64, 5, 4096n, base, 12n, 12n);
  load(120, flags, 8192n, base + 4096n, data, size);
  b.set([0xbf, 37, 0, 0, 0, 0xb8, 60, 0, 0, 0, 0x0f, 5], 4096);
  if (data) b.fill(91, 8192);
  return b;
}

for (const pie of [false, true]) {
  const args = pie ? {...options, loadBias: end - 8192n} : options;
  const kind = pie ? 'relocated PIE' : 'ET_EXEC';
  test(kind + ': the last user byte may be file-backed or BSS', async () => {
    for (const data of [0n, 1n, 4096n]) {
      const elf = image({pie, data});
      for (const load of [translate, fixed]) {
        const p = load(elf, args);
        assert.equal(p.admission.declaredBssBytes, Number(4096n - data));
        assert.equal(await run(p, silent, args), 37);
      }
      assert.equal(await direct(elf, silent, args), 37);
    }
  });
  test(kind + ': refuse W+X and a single BSS byte in the guard before payload transfer', async t => {
    const set = Uint8Array.prototype.set;
    let source;
    const copies = [];
    t.mock.method(Uint8Array.prototype, 'set', function(bytes, offset) {
      if (bytes.buffer === source) copies.push([bytes.byteOffset, bytes.byteLength]);
      return set.call(this, bytes, offset);
    });
    for (const bad of [{flags: 3}, {flags: 7}, {size: 4097n}, {size: 4097n, data: 0n}]) {
      const elf = image({pie, ...bad});
      source = elf.buffer;
      for (const load of [translate, fixed, direct]) {
        copies.length = 0;
        if (load === direct) await assert.rejects(direct(elf, silent, args), RangeError);
        else assert.throws(() => load(elf, args), RangeError);
        assert.deepEqual(copies, [[0, 64], [64, 112]]);
      }
    }
  });
}
