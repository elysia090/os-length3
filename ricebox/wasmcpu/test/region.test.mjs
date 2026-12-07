import test from 'node:test';
import assert from 'node:assert/strict';
import { admitsRegion, configHex, loadProfile, ProfileError, PAGE_BYTES } from '../tools/profile.mjs';
import { corpus } from './region-corpus.mjs';
import {
  ADD, SUB, AND, OR, XOR, assemble, moduleWith, name, regionBody, regionModule, section, sectionsFor, uleb,
} from './wasm-fixture.mjs';

const errorIs = (kind, message) => e =>
  e instanceof ProfileError && e.kind === kind && message.test(e.message);

function rejection(message, bytes) {
  assert.equal(WebAssembly.validate(bytes), true, 'fixture must be legal standard Wasm');
  assert.throws(() => loadProfile(bytes), errorIs('unsupported', message));
}

function withPart(index, byte, instruction = regionBody()) {
  instruction[index] = byte;
  return moduleWith(instruction);
}
const identityHex = '0100000000\n0100000000\n';

test('zero, one and two ordered ALU pairs lower to exactly two words', () => {
  assert.equal(configHex(loadProfile(regionModule())), identityHex);
  assert.equal(configHex(loadProfile(regionModule([[SUB, -2147483648]]))),
    '6b80000000\n0100000000\n');
  assert.equal(configHex(loadProfile(regionModule([[ADD, 1], [XOR, -1]]))),
    '6a00000001\n73ffffffff\n');
  assert.equal(configHex(loadProfile(regionModule([[OR, 0x7fffffff], [AND, -65]]))),
    '727fffffff\n71ffffffbf\n');
});

test('valid padded LEB32 preserves unsigned indices and signed immediates', () => {
  const bytes = moduleWith([
    0x20, 0x81, 0, 0x20, 0x80, 0,
    0x28, 0x82, 0, 0x80, 0,
    0x41, 0xff, 0xff, 0xff, 0xff, 0x7f, ADD,
    0x41, 0x80, 0, XOR,
    0x36, 0x82, 0, 0x80, 0, 0x0b,
  ]);
  assert.equal(WebAssembly.validate(bytes), true);
  assert.equal(configHex(loadProfile(bytes)), '6affffffff\n7300000000\n');
});

test('accepts both export orders and skips valid custom sections without interpreting data', () => {
  const sections = sectionsFor(regionBody(), {
    exports: [2, ...name('mem'), 2, 0, ...name('step'), 0, 0],
    locals: [2, 0, 0x7f, 0, 0x7e],
  });
  const custom = section(0, [...name('fixture'), 0x41, 0xff, 0x6c, 0xff, 0x0b]);
  const bytes = assemble([custom, ...sections.slice(0, 3), custom, ...sections.slice(3), custom]);
  assert.equal(WebAssembly.validate(bytes), true);
  assert.equal(configHex(loadProfile(bytes)), identityHex);
});

const packedBody = [regionBody().length + 1, 0, ...regionBody()];
const rejects = [
  ['no required definitions', /missing required section/, assemble([])],
  ['import section even when empty', /unsupported module section 2/,
    assemble([sectionsFor(regionBody())[0], section(2, [0]), ...sectionsFor(regionBody()).slice(1)])],
  ['data section even when empty', /unsupported module section 11/,
    assemble([...sectionsFor(regionBody()), section(11, [0])])],
  ['wrong result type', /sole function type/,
    moduleWith([...regionBody().slice(0, -1), 0x41, 1, 0x0b], {
      types: [1, 0x60, 2, 0x7f, 0x7f, 1, 0x7f],
    })],
  ['extra unused type', /sole function type/,
    moduleWith(regionBody(), { types: [2, 0x60, 2, 0x7f, 0x7f, 0, 0x60, 0, 0] })],
  ['extra unused function', /one defined function/,
    moduleWith(regionBody(), { funcs: [2, 0, 0], bodies: [2, ...packedBody, ...packedBody] })],
  ['extra unused local', /additional locals/, moduleWith(regionBody(), { locals: [1, 1, 0x7f] })],
  ['missing maximum', /one defined nonshared memory32/,
    moduleWith(regionBody(), { memory: [1, 0, 1] })],
  ['different maximum', /one defined nonshared memory32/,
    moduleWith(regionBody(), { memory: [1, 1, 1, 2] })],
  ['shared memory', /one defined nonshared memory32/,
    moduleWith(regionBody(), { memory: [1, 3, 1, 1] })],
  ['missing export', /exactly two exports/,
    moduleWith(regionBody(), { exports: [1, ...name('step'), 0, 0] })],
  ['wrong export name', /exports must be step/,
    moduleWith(regionBody(), { exports: [2, ...name('step'), 0, 0, ...name('memory'), 2, 0] })],
  ['wrong local ordering', /begin with local.get/, withPart(1, 0)],
  ['nonzero load offset', /expected i32.load/, withPart(6, 4)],
  ['different load alignment', /expected i32.load/, withPart(5, 0)],
  ['nonzero store offset', /expected i32.store/, withPart(9, 4)],
  ['different store alignment', /expected i32.store/, withPart(8, 1)],
  ['third ALU pair', /at most two/, regionModule([[ADD, 5], [AND, -2], [XOR, 3]])],
  ['i32.mul, a valid non-profile opcode', /must be followed by/, regionModule([[0x6c, 2]])],
  ['extra nop after store', /end immediately/, moduleWith([...regionBody().slice(0, -1), 1, 0x0b])],
];
for (const [label, message, bytes] of rejects)
  test('rejects valid Wasm: ' + label, () => rejection(message, bytes));

test('rejects invalid Wasm before classification as an unsupported region', () => {
  const bytes0 = regionModule();
  const wrongVersion = bytes0.slice(); wrongVersion[4] = 2;
  const invalidOpcode = regionModule([[0xff, 1]]);
  const unterminatedLeb = moduleWith([
    ...regionBody().slice(0, 7), 0x41, 0x80, 0x80, 0x80, 0x80, 0x80, ADD,
    ...regionBody().slice(7),
  ]);
  const tooManyStackValues = moduleWith([...regionBody().slice(0, -1), 0x41, 1, 0x0b]);
  const badSectionLength = assemble([...sectionsFor(regionBody()), [0, ...uleb(3), 0]]);
  for (const bytes of [wrongVersion, bytes0.slice(0, -1), invalidOpcode, unterminatedLeb,
                        tooManyStackValues, badSectionLength]) {
    assert.equal(WebAssembly.validate(bytes), false);
    assert.throws(() => loadProfile(bytes), errorIs('invalid', /./));
  }
});

test('all corpus admission labels agree, including page width and raw uint32 limits', () => {
  for (const { id, src, dst, count, admitted } of corpus())
    assert.equal(Number(admitsRegion(src, dst, count)), admitted, id);
  assert.equal(admitsRegion(0xffffffff, 0xffffffff, 0), true);
  for (const args of [[-1, 0, 0], [0, 0x100000000, 0], [0, 0, -1], [0, 0, 0.5],
                      [0, 0, 0x100000000], [0, 0, NaN]])
    assert.equal(admitsRegion(...args), false);
});

test('admission equals alias-by-alias serial order on a boundary-biased finite grid', () => {
  const starts = [0, 1, 4, 8, 12, 16, 32764, 32768, 65524, 65528, 65531, 65532, 65535,
                  65536, 0x80000000, 0xfffffffc, 0xffffffff];
  const reference = (s, d, n) => {
    const build = x => Array.from({ length: n }, (_, i) => x + i * 4);
    const legal = a => a % 4 === 0 && a <= PAGE_BYTES - 4;
    const sources = build(s), destinations = build(d);
    if (!sources.every(legal) || !destinations.every(legal)) return false;
    for (const [i, source] of sources.entries()) for (const [j, destination] of destinations.entries()) {
      if (source !== destination) continue;
      // Wasm reads before its own store; only strictly earlier stores may
      // be observed. Same-edge read/write is undefined by the RAM contract.
      const read = 1 + i, write = 3 + j;
      if (j < i ? write >= read : read >= write) return false;
    }
    return true;
  };
  for (const s of starts) for (const d of starts) for (const n of [0, 1, 2, 3, 4, 9, 17])
    assert.equal(admitsRegion(s, d, n), reference(s, d, n), String([s, d, n]));
});

function native(bytes) {
  const { step, mem } = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
  return { step, view: new DataView(mem.buffer) };
}

for (const delta of [1, 2]) {
  test('delta=' + delta + ' ordered Wasm needs the new value, not an old RAM word', () => {
    const shift = 4 * delta;
    assert.equal(admitsRegion(0, shift, delta), true); // The half-open intervals only touch.
    assert.equal(admitsRegion(0, shift, delta + 1), false);
    const { step, view } = native(regionModule([[ADD, 1]]));
    view.setUint32(0, 10, true);
    view.setUint32(shift, 100, true);
    const ifReadOldData = view.getUint32(shift, true) + 1;
    for (let i = 0; i <= delta; i++) step(i * 4, shift + i * 4);
    assert.equal(view.getUint32(shift, true), 11);
    const actual = view.getUint32(2 * shift, true);
    assert.equal(actual, 12);
    assert.equal(ifReadOldData, 101);
    assert.notEqual(actual, ifReadOldData);
  });
}

test('admitted delta=3 follows a three-chain recurrence in live Wasm memory', () => {
  assert.equal(admitsRegion(0, 12, 13), true);
  const { step, view } = native(regionModule([[ADD, 1]]));
  for (let i = 0; i < 16; i++) view.setUint32(i * 4, 10 ** (1 + i % 3) + (i > 2 ? 9000 : 0), true);
  for (let i = 0; i < 13; i++) step(i * 4, (i + 3) * 4);
  assert.deepEqual(Array.from({ length: 16 }, (_, i) => view.getUint32(i * 4, true)),
    [10, 100, 1000, 11, 101, 1001, 12, 102, 1002, 13, 103, 1003, 14, 104, 1004, 15]);
});

test('admitted reverse overlap reads the original source, then stores', () => {
  assert.equal(admitsRegion(4, 0, 4), true);
  const { step, view } = native(regionModule([[ADD, 1]]));
  [100, 11, 21, 31, 41].forEach((value, i) => view.setUint32(i * 4, value, true));
  for (let i = 0; i < 4; i++) step((i + 1) * 4, i * 4);
  assert.deepEqual(Array.from({ length: 5 }, (_, i) => view.getUint32(i * 4, true)),
    [12, 22, 32, 42, 41]);
});

test('fast-path rejection is not a Wasm trap: unaligned i32 accesses are little endian', () => {
  assert.equal(admitsRegion(1, 9, 1), false);
  const { step, view } = native(regionModule([[ADD, 1]]));
  view.setUint32(1, 0x80badcfe, true);
  step(1, 9);
  assert.deepEqual([...new Uint8Array(view.buffer, 9, 4)], [0xff, 0xdc, 0xba, 0x80]);
});

test('fast-path rejection is not transactional Wasm: an OOB call can follow a successful store', () => {
  assert.equal(admitsRegion(65532, 0, 2), false);
  const { step, view } = native(regionModule([[ADD, 1]]));
  view.setUint32(65532, 9, true);
  step(65532, 0);
  assert.throws(() => step(65536, 4), WebAssembly.RuntimeError);
  assert.equal(view.getUint32(0, true), 10);
});
