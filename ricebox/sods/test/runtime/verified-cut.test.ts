// Real source admission and grants through the ordinary hosted Direct owner.
// The native prefix oracle uses actual x86 arithmetic, not a Sods fallback.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {assemble, module} from './support.ts';
import {captureDirect, wasmMemory, wasmNumber, wasmWord} from './startup-observation.ts';

const setup = (counter: bigint) => [
  'nop', 'movabs $0x76543210fffffff9,%r8', `movabs $${counter},%rcx`, 'stc',
];
const ops = ['add $3,%r8d', 'add $3,%r8d', 'dec %ecx'];
const report = [
  'pushfq', 'push %rcx', 'push %r8', 'mov %rsp,%rsi', 'mov $24,%edx',
  'mov $1,%edi', 'mov $1,%eax', 'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
];
const image = (n: bigint) => [...setup(n), 'head:', ...ops.slice(0,1), 'second:', ops[1]!,
  'dec:', ops[2]!, 'branch:', 'jnz head', 'end:', ...report].join('\n');
const prefix = (n: bigint, funded: number) => [...setup(n),
  ...Array.from({length:Math.floor(funded / 4)}, () => [...ops, 'jnz 1f', '1:']).flat(),
  ...ops.slice(0, funded % 4), ...report].join('\n');
const u64 = (v: bigint) => BigInt.asUintN(64, v);

test('checked affine cut keeps the first funded exit and state at every split', async t => {
  const observation = captureDirect(t);
  const make = await openDirect(module);
  // The X86 CNT starts with nonzero high bits and BOTH parities below.
  for (const laps of [1, 2, 5]) {
    const n = (0x12345678n << 32n) + BigInt(laps);
    const fixture = await assemble(image(n));
    assert.ifError(fixture.native.error);
    assert.equal(fixture.native.status, 37);
    const end = fixture.symbols.get('end')!;
    const terminal = 4 * laps;
    const pcAt = (q: number) => q === terminal ? end :
      fixture.symbols.get(['head','second','dec','branch'][q % 4]!)!;
    for (let q = 0; q <= terminal; q++) {
      const chunks: Buffer[] = [];
      const owner = bootDirect(module, fixture.bytes, (fd, bytes) => {
        assert.equal(fd, 1);
        chunks.push(Buffer.from(bytes));
        return bytes.length;
      });
      owner.enableEntry();
      owner.linkedEntries();
      const e = observation.owner();
      assert.equal(owner.run(4).code, 0);
      const pre = owner.context();
      assert.equal(pre.pc, pcAt(0));
      assert.equal(owner.run(q).code, 0);
      const native = await assemble(prefix(n, q));
      assert.ifError(native.native.error);
      assert.equal(native.native.status, 37);
      const result = owner.context();
      const out = native.native.stdout;
      assert.equal(result.pc, pcAt(q));
      assert.equal(u64(result.gpr[8]!), out.readBigUInt64LE());
      assert.equal(u64(result.gpr[1]!), out.readBigUInt64LE(8));
      assert.equal(result.rflags & 0x8d5n, out.readBigUInt64LE(16) & 0x8d5n);
      assert.deepEqual(result.gpr.filter((_, i) => i !== 8 && i !== 1),
        pre.gpr.filter((_, i) => i !== 8 && i !== 1));
      assert.equal(owner.work().retired, BigInt(4 + q));
      assert.equal(owner.work().units, BigInt(4 + q));
      assert.equal(wasmWord(e, 'sods_work', 48), BigInt(q), 'these retirements must all use the new cut');
      assert.equal(wasmWord(e, 'sods_work', 50), 0n, 'no alternate reached-span retirement');
      assert.equal(owner.run(terminal - q).code, 0);
      assert.equal(owner.context().pc, end);
      assert.equal(wasmWord(e, 'sods_work', 49), 1n, 'exactly the first terminal branch is paid and published');
      assert.equal(wasmWord(e, 'sods_work', 48), BigInt(terminal));
      assert.equal(wasmWord(e, 'sods_work', 9), 0n, 'no compiled tier ran the covered loop');
      const exit = owner.run(100);
      assert.equal(exit.exit, 37);
      assert.deepEqual(Buffer.concat(chunks), fixture.native.stdout);
    }
    const chunks: Buffer[] = [];
    assert.equal(await make(fixture.bytes, (fd, data) => {
      assert.equal(fd, 1);
      chunks.push(Buffer.from(data));
      return data.length;
    }), 37);
    assert.deepEqual(Buffer.concat(chunks), fixture.native.stdout);
    assert.equal(wasmWord(observation.owner(), 'sods_work', 48), BigInt(terminal));
    assert.equal(wasmWord(observation.owner(), 'sods_work', 50), 0n);
  }
  assert.deepEqual(observation.peers, []);
});

test('zero seeds wrap without a paid exit and a changed certificate never runs through the scalar route', async t => {
  const observation = captureDirect(t);
  // Do not run this fixture to completion on Linux: the initial zero is the
  // modulus-away root, not an immediate exit.
  const fixture = await assemble(image(0x1234567800000000n), false, false);
  const owner = bootDirect(module, fixture.bytes, () => assert.fail('no I/O is funded'));
  owner.enableEntry();
  owner.linkedEntries();
  const e = observation.owner();
  assert.equal(owner.run(4).code, 0);
  assert.equal(owner.run(8).code, 0);
  const before = owner.context();
  assert.equal(before.pc, fixture.symbols.get('head'));
  assert.equal(before.gpr[1], 0xffff_fffen);
  assert.equal(wasmWord(e, 'sods_work', 48), 8n);
  assert.equal(wasmWord(e, 'sods_work', 49), 0n);

  // The exported Wasm memory's raw host can change bytes without advancing
  // the resident page index. The candidate must still refuse without a write.
  const second = fixture.symbols.get('second')!;
  const ptr = wasmNumber(e, 'sods_program_address', second, 4n, 1);
  assert.notEqual(ptr, -1);
  const bytes = new Uint8Array(wasmMemory(e).buffer, ptr >>> 0, 4);
  assert.deepEqual([...bytes], [0x41, 0x83, 0xc0, 3]);
  bytes[3] = 9;
  const stop = owner.run(2);
  assert.equal(stop.code, 12);
  assert.equal(stop.cutRefusal, 'bytes');
  assert.deepEqual(owner.context(), before);
  assert.equal(owner.work().retired, 12n);
  assert.equal(wasmWord(e, 'sods_work', 50), 0n);
  assert.equal(owner.run(0).code, 0);
  bytes[3] = 3;
  // Revalidation after restoring raw bytes is explicit and uses the same cut.
  assert.equal(owner.run(1).code, 0);
  assert.equal(wasmWord(e, 'sods_work', 48), 9n);
  assert.equal(wasmWord(e, 'sods_work', 50), 0n);
});

test('an overlapping stream stops by name without replacing certified joins and restarts', async t => {
  const observation = captureDirect(t);
  const fixture = await assemble([
    'nop', 'xor %eax,%eax', 'mov $1,%ecx', 'mov $2,%edx',
    'outer:', '.byte 0x83,0xc0,5,0x83,0xc0',
    'inner:', '.byte 5', 'dec %ecx', 'outer_branch:', 'jnz outer',
    'outer_exit:', '.byte 0x05,0xff,0xc9,0x75,0xf6',
    'dec %edx', 'jnz inner', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ].join('\n'));
  assert.ifError(fixture.native.error);
  assert.equal(fixture.native.status, 37);
  const owner = bootDirect(module, fixture.bytes, () => assert.fail('no I/O is funded'));
  owner.enableEntry();
  owner.linkedEntries();
  const e = observation.owner();
  assert.equal(owner.run(4).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('outer'));
  assert.equal(owner.run(3).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('outer_branch'));
  assert.equal(owner.run(1).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('outer_exit'));
  assert.equal(wasmWord(e, 'sods_work', 48), 4n);
  assert.equal(wasmWord(e, 'sods_work', 49), 1n);
  assert.equal(owner.run(3).code, 0);
  const before = owner.context();
  const paid = owner.work();
  assert.equal(before.pc, fixture.symbols.get('inner'));
  for (const budget of [1, 7]) {
    const stop = owner.run(budget);
    assert.equal(stop.code, 12);
    assert.equal(stop.cutRefusal, 'overlap');
    assert.deepEqual(owner.context(), before);
    assert.equal(owner.work().retired, paid.retired);
    assert.equal(owner.work().units, paid.units);
    assert.equal(wasmWord(e, 'sods_work', 48), 4n);
    assert.equal(wasmWord(e, 'sods_work', 50), 0n);
  }
});

test('linked-only raw Direct stays ordinary without entry activation', async t => {
  const observation = captureDirect(t);
  const fixture = await assemble(image(2n));
  assert.ifError(fixture.native.error);
  assert.equal(fixture.native.status, 37);
  const chunks: Buffer[] = [];
  const owner = bootDirect(module, fixture.bytes, (fd, data) => {
    assert.equal(fd, 1);
    chunks.push(Buffer.from(data));
    return data.length;
  });
  owner.linkedEntries();
  const e = observation.owner();
  assert.equal(owner.run(4).code, 0);
  assert.equal(owner.run(8).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('end'));
  assert.equal(owner.work().retired, 12n);
  assert.equal(wasmWord(e, 'sods_work', 47), 0n);
  assert.equal(wasmWord(e, 'sods_work', 48), 0n);
  assert.equal(owner.run(100).exit, 37);
  assert.deepEqual(Buffer.concat(chunks), fixture.native.stdout);
});

test('the ordinary grouped prefix redispatches at a later checked start', async t => {
  const observation = captureDirect(t);
  const fixture = await assemble([
    'nop', 'xor %r9d,%r9d', 'mov $2,%ecx', 'jmp cut',
    'prefix:', 'sub $1,%eax', 'sub $1,%eax',
    'cut:', 'add $3,%eax', 'add $3,%eax', 'dec %ecx', 'jnz cut',
    'after:', 'test %r9d,%r9d', 'jnz finish', 'inc %r9d', 'mov $2,%ecx', 'jmp prefix',
    'finish:', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ].join('\n'));
  assert.ifError(fixture.native.error);
  assert.equal(fixture.native.status, 37);
  const owner = bootDirect(module, fixture.bytes, () => assert.fail('no I/O is funded'));
  owner.enableEntry();
  owner.linkedEntries();
  const e = observation.owner();
  assert.equal(owner.run(4).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('cut'));
  assert.equal(owner.run(8).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('after'));
  assert.equal(wasmWord(e, 'sods_work', 48), 8n);

  assert.equal(owner.run(5).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('prefix'));
  assert.equal(owner.run(6).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('cut'));
  assert.equal(wasmWord(e, 'sods_work', 50), 2n);
  assert.equal(wasmWord(e, 'sods_work', 48), 12n);
  assert.equal(owner.run(4).code, 0);
  assert.equal(owner.context().pc, fixture.symbols.get('after'));
  assert.equal(wasmWord(e, 'sods_work', 48), 16n);
  assert.equal(owner.work().retired, 27n);
  assert.equal(owner.run(100).exit, 37);
});


test('mixed immediate ADD/SUB encodings use the same checked path at every paid boundary', async t => {
  const observation = captureDirect(t);
  const ops = ['add $-1,%r8d', 'add $-1,%r8d', 'sub $0x108,%r8d',
    'sub $1,%r8d', 'add $0x109,%r8d', 'dec %ecx'];
  const places = ops.map((_, i) => 'step' + i);
  const lap = ops.length + 1;
  const counter = 0x1234567800000003n;
  const complete = await assemble([...setup(counter),
    ...ops.flatMap((instruction, i) => [places[i] + ':', instruction]),
    'latch:', 'jnz step0', 'finish:', ...report].join('\n'));
  assert.ifError(complete.native.error);
  assert.equal(complete.native.status, 37);
  const pcs = places.concat('latch').map(name => complete.symbols.get(name)!);
  assert.ok(pcs[2]! - pcs[1]! < pcs[3]! - pcs[2]!);
  const finish = complete.symbols.get('finish')!;

  for (let funded = 0; funded <= 3 * lap; funded++) {
    const chunks: Buffer[] = [];
    const owner = bootDirect(module, complete.bytes, (fd, bytes) => {
      assert.equal(fd, 1);
      chunks.push(Buffer.from(bytes));
      return bytes.length;
    });
    owner.enableEntry();
    owner.linkedEntries();
    const e = observation.owner();
    assert.equal(owner.run(4).code, 0);
    const before = owner.context();
    assert.equal(before.pc, pcs[0]);
    const oracle = await assemble([...setup(counter),
      ...Array.from({length: Math.floor(funded / lap)}, () => [...ops, 'jnz 1f', '1:']).flat(),
      ...ops.slice(0, funded % lap), ...report].join('\n'));
    assert.ifError(oracle.native.error);
    assert.equal(oracle.native.status, 37);
    assert.equal(owner.run(funded).code, 0);
    const actual = owner.context(), expected = oracle.native.stdout;
    assert.equal(actual.pc, funded === 3 * lap ? finish : pcs[funded % lap]);
    assert.equal(u64(actual.gpr[8]!), expected.readBigUInt64LE());
    assert.equal(u64(actual.gpr[1]!), expected.readBigUInt64LE(8));
    assert.equal(actual.rflags & 0x8d5n, expected.readBigUInt64LE(16) & 0x8d5n);
    assert.deepEqual(actual.gpr.filter((_, i) => i !== 8 && i !== 1),
      before.gpr.filter((_, i) => i !== 8 && i !== 1));
    assert.equal(wasmWord(e, 'sods_work', 48), BigInt(funded));
    assert.equal(wasmWord(e, 'sods_work', 50), 0n);
    assert.equal(owner.run(3 * lap - funded).code, 0);
    assert.equal(owner.context().pc, finish);
    assert.equal(wasmWord(e, 'sods_work', 48), BigInt(3 * lap));
    assert.equal(wasmWord(e, 'sods_work', 49), 1n);
    assert.equal(wasmWord(e, 'sods_work', 9), 0n);
    assert.equal(owner.work().retired, BigInt(4 + 3 * lap));
    assert.equal(owner.run(100).exit, 37);
    assert.deepEqual(Buffer.concat(chunks), complete.native.stdout);
  }
});
