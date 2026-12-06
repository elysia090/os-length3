import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import assert from 'node:assert/strict';
import { admitsRegion, configHex, loadProfile, PAGE_BYTES, PAGE_WORDS } from '../tools/profile.mjs';
import { corpus } from './region-corpus.mjs';

const wordHex = n => n.toString(16).padStart(8, '0') + '\n';
const memoryHex = view => {
  const words = [];
  for (let i = 0; i < PAGE_BYTES; i += 4) words.push(wordHex(view.getUint32(i, true)));
  return words.join('');
};

function memoryForCase(bytes, src, dst, count, admitted, salt) {
  // An ordinary independently compiled Wasm instance with its real memory
  // and real step export, given the same binary received by the loader.
  const { step, mem } = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
  const memory = new DataView(mem.buffer);
  assert.equal(memory.byteLength, PAGE_BYTES);
  for (let i = 0; i < PAGE_WORDS; i++) {
    // Odd multiplier + XOR gives a distinct word at every address.
    const value = Math.imul(i ^ salt, 0x9e3779b9) ^ 0x13579bdf;
    memory.setUint32(i * 4, value >>> 0, true);
  }
  const before = memoryHex(memory);
  // Rejected regions issue no hardware memory requests. This expected image
  // is NOT what ordinary Wasm promises: it may execute or trap after writes.
  if (!admitted) return { before, after: before };

  // Use the same live memory for every call. A far-forward overlap may
  // read what a prior iteration wrote; an initial source snapshot is wrong.
  for (let i = 0; i < count; i++) step(src + i * 4, dst + i * 4);
  return { before, after: memoryHex(memory) };
}

const [outDir, ...extra] = process.argv.slice(2);
if (!outDir || extra.length) {
  process.stderr.write('usage: node test/region-vectors.mjs OUT_DIR\n');
  process.exitCode = 2;
} else {
  const cases = corpus();
  let admittedCount = 0;
  mkdirSync(outDir, { recursive: true });
  for (const [index, { id, src, dst, count, admitted, bytes }] of cases.entries()) {
    assert.equal(Number(admitsRegion(src, dst, count)), admitted, id);
    const config = configHex(loadProfile(bytes));
    const { before, after } = memoryForCase(bytes, src, dst, count, admitted, index + 1);
    const dir = join(outDir, id);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, 'config.hex'), config);
    writeFileSync(join(dir, 'args.hex'), [src, dst, count, admitted].map(wordHex).join(''));
    writeFileSync(join(dir, 'before.hex'), before);
    writeFileSync(join(dir, 'after.hex'), after);
    admittedCount += admitted;
  }
  writeFileSync(join(outDir, 'cases.txt'), cases.map(({ id }) => id + '\n').join(''));
  console.log(cases.length + ' region vectors: ' + admittedCount + ' native Wasm oracles, ' +
    (cases.length - admittedCount) + ' admission rejections, 16384 words checked per image');
}
