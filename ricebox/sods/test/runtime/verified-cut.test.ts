// Real source admission and grants through the ordinary hosted Direct owner.
// The native prefix oracle uses actual x86 arithmetic, not a Sods fallback.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {assemble, module, runNative} from './support.ts';
import {captureDirect, wasmMemory, wasmNumber, wasmWord} from './startup-observation.ts';

async function prefixOutput(code: string) {
  const native = await runNative(code);
  assert.ifError(native.error);
  assert.equal(native.status, 37);
  return native.stdout;
}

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
      const out = await prefixOutput(prefix(n, q));
      const result = owner.context();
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
  assert.equal(owner.executionUnits(), 12n);
  assert.equal(wasmWord(e, 'sods_work', 50), 0n);
  assert.equal(owner.run(0).code, 0);
  assert.equal(owner.executionUnits(), 12n);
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
    const expected = await prefixOutput([...setup(counter),
      ...Array.from({length: Math.floor(funded / lap)}, () => [...ops, 'jnz 1f', '1:']).flat(),
      ...ops.slice(0, funded % lap), ...report].join('\n'));
    assert.equal(owner.run(funded).code, 0);
    const actual = owner.context();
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


test('one checked polynomial cut finds the first real guard and publishes every budget restart', async t => {
  const watch = captureDirect(t);
  for (const keepFlags of [false,true]) {
    const phases = ['mov %r8,%r11', 'imul %r9,%r11', 'add %r11,%r10',
      'add $1,%r8', 'add $1,%r9', 'cmp %r12,%r10',
      // Register moves preserve the actual CMP producer, including on resume.
      ...(keepFlags ? ['mov %r11,%r11'] : []), 'je done', 'dec %rcx', 'jnz body0'];
    const lap = phases.length;
    const labels = phases.map((_, index) => 'body' + index);
    const results = [
      'pushfq', 'push %rcx', 'push %r11', 'push %r10', 'push %r9', 'push %r8',
      'mov %rsp,%rsi', 'mov $48,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
      'mov $37,%edi', 'mov $60,%eax', 'syscall',
    ];
    for (const [counter, target, original] of [[1,23,9], [2,23,16], [4,23,16], [4,1,36]]) {
      const terminal = original + (keepFlags ? Math.ceil(original / 9) : 0);
      const start = ['nop', 'mov $2,%r8', 'mov $4,%r9', 'xor %r10d,%r10d',
        'mov $123,%r11', `mov $${target},%r12`, `mov $${counter},%ecx`, 'jmp body0'];
      const code = [...start, ...phases.flatMap((op, i) => [labels[i]! + ':', op]), 'done:', ...results];
      const image = await assemble(code.join('\n'));
      assert.ifError(image.native.error);
      assert.equal(image.native.status, 37);
      const finish = image.symbols.get('done')!;
      const pcs = labels.map(name => image.symbols.get(name)!);
      for (let q = 0; q <= terminal; q++) {
        const chunks: Buffer[] = [];
        const owner = bootDirect(module, image.bytes, (fd, bytes) => {
          assert.equal(fd, 1);
          chunks.push(Buffer.from(bytes));
          return bytes.length;
        });
        owner.enableEntry();
        owner.linkedEntries();
        const e = watch.owner();
        assert.equal(owner.run(start.length).code, 0);
        assert.equal(owner.context().pc, pcs[0]);
        const unrolled = (count: number) => Array.from({length: count}, (_, i) => {
          const op = phases[i % lap]!;
          // Preserve the real flag consumer without making the oracle repeat.
          return op.startsWith('j') ? [op.split(' ')[0] + ' 1f','1:'] : [op];
        }).flat();
        const oracle = await prefixOutput([...start.slice(0,-1),...unrolled(q),...results].join('\n'));
        assert.equal(owner.run(q).code, 0);
        const actual = owner.context();
        assert.equal(actual.pc, q === terminal ? finish : pcs[q % lap], `first cut ${q} of ${terminal}`);
        for (const [i, r] of [8,9,10,11,1].entries()) {
          assert.equal(u64(actual.gpr[r]!), oracle.readBigUInt64LE(8*i));
        }
        // Native IMUL defines only CF and OF at that immediate cut.
        const flagMask = q % lap === 2 ? 0x801n : 0x8d5n;
        assert.equal(actual.rflags & flagMask, oracle.readBigUInt64LE(40) & flagMask);
        assert.equal(wasmWord(e, 'sods_work', 48), BigInt(q));
        assert.equal(wasmWord(e, 'sods_work', 50), 0n);
        assert.equal(owner.run(terminal-q).code, 0);
        assert.equal(owner.context().pc, finish);
        assert.equal(wasmWord(e, 'sods_work', 48), BigInt(terminal));
        assert.equal(wasmWord(e, 'sods_work', 49), 1n);
        assert.equal(wasmWord(e, 'sods_work', 9), 0n);
        assert.equal(owner.work().retired, BigInt(start.length+terminal));
        assert.equal(owner.run(100).exit, 37);
        assert.deepEqual(Buffer.concat(chunks), image.native.stdout);
      }
    }
  }
});


test('the default Direct SDK crosses a million triangular laps at the proved guard', async t => {
  const watch = captureDirect(t);
  const laps = 1_048_889n;
  // Σ (j+2)(j+4), no wrap anywhere in this range. This is a separate
  // independent oracle for the first polynomial hit, not a retry cap.
  const target = laps*(laps-1n)*(2n*laps-1n)/6n + 3n*laps*(laps-1n) + 8n*laps;
  const code = [
    'nop', 'mov $2,%r8', 'mov $4,%r9', 'xor %r10d,%r10d', 'mov $123,%r11',
    `movabs $${target},%r12`, `mov $${laps+11n},%ecx`, 'jmp head',
    'head:', 'mov %r8,%r11', 'imul %r9,%r11', 'add %r11,%r10',
    'add $1,%r8', 'add $1,%r9', 'cmp %r12,%r10', 'je done', 'dec %rcx', 'jnz head',
    'done:', 'push %rcx', 'push %r10', 'push %r9', 'push %r8', 'mov %rsp,%rsi',
    'mov $32,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
    'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ];
  const image = await assemble(code.join('\n'));
  assert.ifError(image.native.error);
  assert.equal(image.native.status, 37);
  for (const [i, value] of [laps+2n,laps+4n,target,12n].entries()) {
    assert.equal(image.native.stdout.readBigUInt64LE(8*i), value);
  }

  const run = await openDirect(module);
  const chunks: Buffer[] = [];
  assert.equal(await run(image.bytes, (fd, bytes) => {
    assert.equal(fd, 1);
    chunks.push(Buffer.from(bytes));
    return bytes.length;
  }), 37);
  assert.deepEqual(Buffer.concat(chunks), image.native.stdout);
  const e = watch.owner();
  assert.equal(wasmWord(e, 'sods_work', 48), 9n*(laps-1n)+7n);
  assert.equal(wasmWord(e, 'sods_work', 49), 1n);
  assert.equal(wasmWord(e, 'sods_work', 50), 0n);
});

test('one symbolic carrier proves a coupled lap and its live rank-zero observer', async t => {
  const watch = captureDirect(t);
  // (x,y) becomes (2x-y,x). Delta^2 of either coordinate is zero,
  // despite the interdependent updates and no multiplication instruction.
  // The scratch guard also sees an arbitrary input at rank zero.
  const ops = ['cmp $777,%r11', 'je done', 'mov %r8,%r11',
    'add %r8,%r8', 'sub %r9,%r8', 'mov %r11,%r9',
    'cmp $13,%r8', 'je done', 'dec %rcx', 'jnz h0'];
  const result = [
    'pushfq', 'push %rcx', 'push %r11', 'push %r9', 'push %r8',
    'mov %rsp,%rsi', 'mov $40,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
    'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ];
  const originalBase=new Map<number,bigint>();
  const originalView=new Map<string,bigint[]>();
  for (const permuted of [false,true]) {
    const physical: Record<string,string> = { '%r8':'%r12','%r9':'%r13','%r11':'%r14' };
    const rename = (line: string) => permuted
      ? line.replace(/%r(?:8|9|11)\b/g, name=>physical[name]!) : line;
    const regs = permuted ? [12,13,14,1] : [8,9,11,1];
    for (const [incoming, terminal] of [[777,2],[99,28]]) {
      const setup = ['nop','mov $7,%r8','mov $5,%r9', 'mov $'+incoming+',%r11',
        'mov $20,%rcx','jmp h0'];
      // Jump around the padding; only the layout changes, never the paid
      // sequence. All renamed registers are explicit, high-bank Qword GPRs.
      const source = [...setup, ...(permuted ? ['.space 257'] : []),
        ...ops.flatMap((op,i)=>['h'+i+':',op]), 'done:', ...result].map(rename);
      const fixture = await assemble(source.join('\n'));
      assert.ifError(fixture.native.error);
      assert.equal(fixture.native.status, 37);
      const base = fixture.symbols.get('h0')!;
      if (permuted) assert.notEqual(base, originalBase.get(incoming));
      else originalBase.set(incoming,base);
      for (let q=0; q<=terminal; ++q) {
        const observed: Buffer[] = [];
        const owner = bootDirect(module, fixture.bytes, (fd, bytes) => {
          assert.equal(fd,1);
          observed.push(Buffer.from(bytes));
          return bytes.length;
        });
        owner.enableEntry();
        owner.linkedEntries();
        const e = watch.owner();
        assert.equal(owner.run(setup.length).code,0);
        assert.equal(owner.run(q).code,0);
        const expectedPC = fixture.symbols.get(q===terminal ? 'done' : 'h'+(q%ops.length));
        const live = owner.context();
        assert.equal(live.pc, expectedPC);
        const executed = Array.from({ length:q }, (_, i) => {
          const op=ops[i%ops.length]!;
          return op.startsWith('j') ? [op.split(' ')[0]+' 1f','1:'] : [op];
        }).flat();
        const oracle = await prefixOutput([...setup.slice(0,-1),...executed,...result].map(rename).join('\n'));
        const projected = regs.map(i=>u64(live.gpr[i]!));
        for (const [index, value] of projected.entries()) {
          assert.equal(value,oracle.readBigUInt64LE(8*index));
        }
        const flags=live.rflags & 0x8d5n;
        assert.equal(flags,oracle.readBigUInt64LE(32) & 0x8d5n);
        const key=incoming+':'+q;
        const view=[...projected,flags,live.pc-base,owner.work().retired];
        if (permuted) assert.deepEqual(view,originalView.get(key));
        else originalView.set(key,view);
        assert.equal(wasmWord(e,'sods_work',48),BigInt(q));
        assert.equal(wasmWord(e,'sods_work',50),0n);
        assert.equal(owner.run(terminal-q).code,0);
        assert.equal(owner.context().pc,fixture.symbols.get('done'));
        assert.equal(wasmWord(e,'sods_work',49),1n);
        assert.equal(owner.run(100).exit,37);
        assert.deepEqual(Buffer.concat(observed),fixture.native.stdout);
      }
    }
  }
});

test('ordered checked edges keep the actual successor at every paid restart', async t => {
  const watch = captureDirect(t);
  const ops = [
    'mov %r8,%r8', 'jnz h2', // Identical successors: no observer or incoming ZF premise.
    'cmp $0,%r11', 'jnz h5', // Nonzero departs to a witnessed interior start.
    'add $7,%r8', 'mov $0,%r11', 'add $1,%r9',
    'cmp %r12,%r8', 'je done', // Same lap: an earlier zero can beat a later nonzero.
    'cmp $0,%r9', 'je h0', // A quiet taken edge; nonzero departs at the paid latch.
  ];
  const labels = ops.map((_, i) => 'h' + i);
  const round = ops.map((_, i) => i);
  const skip = round.filter(i => i !== 4);
  const report = [
    'pushfq', 'push %r12', 'push %r11', 'push %r9', 'push %r8',
    'mov %rsp,%rsi', 'mov $40,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
    'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ];
  const cases = [
    {scratch:0, goal:99, path:[...round, ...round]},
    {scratch:3, goal:99, path:[...skip, ...round]},
    {scratch:0, goal:19, path:[...round, ...round.slice(0,9)]},
    {scratch:3, goal:5, path:skip.slice(0,8)},
  ];
  for (const {scratch,goal,path} of cases) {
    const start = ['nop', 'mov $5,%r8', 'mov $-1,%r9',
      'mov $'+scratch+',%r11', 'mov $'+goal+',%r12', 'jmp h0'];
    const fixture = await assemble([...start, ...ops.flatMap((op, i)=>[labels[i]+':',op]),
      'done:', ...report].join('\n'));
    assert.ifError(fixture.native.error);
    assert.equal(fixture.native.status,37);
    const at = (q: number) => fixture.symbols.get(q === path.length ? 'done' : labels[path[q]]);
    const departures = (q: number) => BigInt(Number(scratch !== 0 && q >= 4) + Number(q === path.length));
    for (let q=0; q<=path.length; ++q) {
      // The native prefix executes precisely the known path. Each conditional
      // consumes the original flags, but its target and fallthrough coincide.
      const prefix = path.slice(0,q).flatMap(i=>ops[i]!.startsWith('j')
        ? [ops[i]!.split(' ')[0]+' 1f','1:'] : [ops[i]!]);
      const oracle = await prefixOutput([...start.slice(0,-1),...prefix,...report].join('\n'));
      const stdout: Buffer[] = [];
      const owner = bootDirect(module, fixture.bytes, (fd, bytes)=>{
        assert.equal(fd,1);
        stdout.push(Buffer.from(bytes)); return bytes.length;
      });
      owner.enableEntry();
      owner.linkedEntries();
      const e = watch.owner();
      assert.equal(owner.run(start.length).code,0);
      assert.equal(owner.context().pc,at(0));
      assert.equal(owner.run(q).code,0);
      const state=owner.context();
      assert.equal(state.pc,at(q), 'exact paid successor at '+q+' of '+path.length);
      for (const [i,r] of [8,9,11,12].entries()) {
        assert.equal(u64(state.gpr[r]!),oracle.readBigUInt64LE(8*i));
      }
      assert.equal(state.rflags & 0x8d5n,oracle.readBigUInt64LE(32) & 0x8d5n);
      assert.equal(owner.work().retired,BigInt(start.length+q));
      assert.equal(wasmWord(e,'sods_work',48),BigInt(q));
      assert.equal(wasmWord(e,'sods_work',49),departures(q));
      assert.equal(wasmWord(e,'sods_work',50),0n);
      assert.equal(owner.run(path.length-q).code,0);
      assert.equal(owner.context().pc,at(path.length));
      assert.equal(owner.work().retired,BigInt(start.length+path.length));
      assert.equal(wasmWord(e,'sods_work',48),BigInt(path.length));
      assert.equal(wasmWord(e,'sods_work',49),departures(path.length));
      assert.equal(wasmWord(e,'sods_work',50),0n);
      assert.equal(owner.run(100).exit,37);
      assert.deepEqual(Buffer.concat(stdout),fixture.native.stdout);
    }
    const open = await openDirect(module);
    const stdout: Buffer[] = [];
    assert.equal(await open(fixture.bytes, (fd, bytes)=>{
      assert.equal(fd,1);
      stdout.push(Buffer.from(bytes)); return bytes.length;
    }),37);
    assert.deepEqual(Buffer.concat(stdout),fixture.native.stdout);
    const sdk = watch.owner();
    assert.equal(wasmWord(sdk,'sods_work',48),BigInt(path.length));
    assert.equal(wasmWord(sdk,'sods_work',49),departures(path.length));
    assert.equal(wasmWord(sdk,'sods_work',50),0n);
  }
});

test('a paid interior departure still leaves a bounded checked quiet jump', async t => {
  const watch = captureDirect(t);
  for (const laps of [71, 1_048_889]) {
    const goal=5n+7n*BigInt(laps);
    // The first trip skips one write; the next laps each add seven.
    // The last trip leaves at its earlier equality guard, before the latch.
    const total=10+11*(laps-1)+9;
    const start=['nop','mov $5,%r8','mov $0,%r9','mov $3,%r11','mov $'+goal+',%r12','jmp h0'];
    const body=['mov %r8,%r8', 'jne h2', 'cmp $0,%r11', 'jne h5',
      'add $7,%r8', 'mov $0,%r11', 'mov %r9,%r9', 'cmp %r12,%r8',
      'je done', 'cmp $0,%r9', 'je h0'];
    const report=['pushfq','push %r11','push %r8','mov %rsp,%rsi',
      'mov $24,%edx','mov $1,%edi','mov $1,%eax','syscall','mov $37,%edi','mov $60,%eax','syscall'];
    const image=await assemble([...start,...body.flatMap((op,i)=>['h'+i+':',op]),'done:',...report].join('\n'));
    assert.ifError(image.native.error);
    assert.equal(image.native.status,37);
    assert.equal(image.native.stdout.readBigUInt64LE(),goal);
    assert.equal(image.native.stdout.readBigUInt64LE(8),0n);
    for(const [grant,landing,calls] of [[4,'h5',1n],[total-1,'h8',2n],[total,'done',2n]] as const){
      const stdout: Buffer[]=[];
      const owner=bootDirect(module,image.bytes,(fd,bytes)=>{
        assert.equal(fd,1); stdout.push(Buffer.from(bytes)); return bytes.length;
      });
      owner.enableEntry();
      owner.linkedEntries();
      const e=watch.owner();
      assert.equal(owner.run(start.length).code,0);
      assert.equal(owner.run(grant).code,0);
      assert.equal(owner.context().pc,image.symbols.get(landing));
      assert.equal(owner.work().retired,BigInt(start.length+grant));
      assert.equal(wasmWord(e,'sods_work',47),calls);
      assert.equal(wasmWord(e,'sods_work',48),BigInt(grant));
      assert.equal(wasmWord(e,'sods_work',49),grant===total?2n:1n);
      assert.equal(wasmWord(e,'sods_work',50),0n);
      const context=owner.context();
      assert.equal(u64(context.gpr[8]!),grant===4?5n:goal);
      assert.equal(u64(context.gpr[11]!),grant===4?3n:0n);
      if (grant !== 4) assert.equal(context.rflags & 0x8d5n,image.native.stdout.readBigUInt64LE(16)&0x8d5n);
      assert.equal(owner.run(total-grant).code,0);
      assert.equal(owner.context().pc,image.symbols.get('done'));
      assert.equal(owner.work().retired,BigInt(start.length+total));
      assert.equal(wasmWord(e,'sods_work',47),grant===total-1?3n:2n);
      assert.equal(wasmWord(e,'sods_work',48),BigInt(total));
      assert.equal(wasmWord(e,'sods_work',49),2n);
      assert.equal(wasmWord(e,'sods_work',50),0n);
      assert.equal(owner.run(100).exit,37);
      assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
    }
  }
});

const orderedReport = [
  'pushfq','push %rcx','push %r13','push %r9','push %r8','mov %rsp,%rsi',
  'mov $40,%edx','mov $1,%edi','mov $1,%eax','syscall','mov $37,%edi','mov $60,%eax','syscall',
];
const orderedFixture = async (x: bigint, y: bigint, dx: number, dy: number, test: string,
  producer: 'cmp'|'sub', laps: number) => {
  const start = ['nop', 'movabs $'+u64(x)+',%r8', 'movabs $'+u64(y)+',%r9',
    'mov $77,%r13', 'mov $'+(laps+11)+',%ecx', 'jmp h0'];
  const steps = ['add $'+dx+',%r8', 'add $'+dy+',%r9', 'mov %r8,%r13',
    producer+' %r9,%r13', 'mov %r13,%r13', test+' done', 'dec %rcx', 'jnz h0'];
  const image = await assemble([...start,...steps.flatMap((op,i)=>['h'+i+':',op]),'done:', ...orderedReport].join('\n'));
  assert.ifError(image.native.error);
  assert.equal(image.native.status,37);
  const terminal = (laps-1)*steps.length+6;
  assert.equal(image.native.stdout.readBigUInt64LE(0),u64(x+BigInt(dx)*BigInt(laps)));
  assert.equal(image.native.stdout.readBigUInt64LE(8),u64(y+BigInt(dy)*BigInt(laps)));
  assert.equal(image.native.stdout.readBigUInt64LE(24),12n, 'native exited at the ordered guard');
  return {start,steps,image,terminal};
};

test('one checked order observer handles both moving words at every cut', async t => {
  const watch=captureDirect(t);
  for(const [x,y,dx,dy,test,producer,laps] of [
    [(1n<<64n)-11n,2n,3,2,'jb','cmp',4],
    [(1n<<63n)-16n,-7n,4,1,'jl','cmp',4],
    [17n,2n,1,4,'jbe','cmp',5],
    [-24n,7n,8,1,'jg','sub',5],
  ] as const) {
    const {start,steps,image,terminal}=await orderedFixture(x,y,dx,dy,test,producer,laps);
    const end=image.symbols.get('done');
    for(let q=0; q<=terminal; ++q) {
      const prefix=Array.from({length:q},(_,i)=>{
        const op=steps[i%steps.length]!;
        return op.startsWith('j')?[op.split(' ')[0]+' 1f','1:']:[op];
      }).flat();
      const oracle = await prefixOutput([...start.slice(0,-1),...prefix,...orderedReport].join('\n'));
      const stdout:Buffer[]=[];
      const owner=bootDirect(module,image.bytes,(fd,bytes)=>{
        assert.equal(fd,1); stdout.push(Buffer.from(bytes)); return bytes.length;
      });
      owner.enableEntry();
      owner.linkedEntries();
      const e=watch.owner();
      assert.equal(owner.run(start.length).code,0);
      assert.equal(owner.run(q).code,0);
      const live=owner.context();
      assert.equal(live.pc,q===terminal?end:image.symbols.get('h'+(q%steps.length)));
      for(const [i,r] of [8,9,13,1].entries()) {
        assert.equal(u64(live.gpr[r]!),oracle.readBigUInt64LE(i*8));
      }
      assert.equal(live.rflags&0x8d5n,oracle.readBigUInt64LE(32)&0x8d5n);
      assert.equal(owner.work().retired,BigInt(start.length+q));
      assert.equal(wasmWord(e,'sods_work',48),BigInt(q));
      assert.equal(wasmWord(e,'sods_work',49),BigInt(q===terminal));
      assert.equal(owner.run(terminal-q).code,0);
      assert.equal(owner.context().pc,end);
      assert.equal(owner.work().retired,BigInt(start.length+terminal));
      assert.equal(wasmWord(e,'sods_work',48),BigInt(terminal));
      assert.equal(wasmWord(e,'sods_work',49),1n);
      assert.equal(wasmWord(e,'sods_work',50),0n);
      assert.equal(owner.run(100).exit,37);
      assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
    }
    const run=await openDirect(module);
    const stdout:Buffer[]=[];
    assert.equal(await run(image.bytes,(fd,bytes)=>{
      assert.equal(fd,1);stdout.push(Buffer.from(bytes));return bytes.length;
    }),37);
    assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
    assert.equal(wasmWord(watch.owner(),'sods_work',48),BigInt(terminal));
    assert.equal(wasmWord(watch.owner(),'sods_work',50),0n);
  }
});

test('the ordered cut crosses full-width wrap without scanning a million funded laps', async t => {
  const watch=captureDirect(t);
  const laps=1_048_889;
  const {start,steps,image,terminal}=await orderedFixture((1n<<64n)-BigInt(laps),0n,1,2,'jb','cmp',laps);
  for(const grant of [0,terminal-1,terminal]) {
    const stdout:Buffer[]=[];
    const owner=bootDirect(module,image.bytes,(fd,bytes)=>{
      assert.equal(fd,1); stdout.push(Buffer.from(bytes)); return bytes.length;
    });
    owner.enableEntry();
    owner.linkedEntries();
    const e=watch.owner();
    assert.equal(owner.run(start.length).code,0);
    assert.equal(owner.run(grant).code,0);
    assert.equal(owner.context().pc, grant===terminal ? image.symbols.get('done') :
      image.symbols.get('h'+(grant%steps.length)));
    assert.equal(wasmWord(e,'sods_work',48),BigInt(grant));
    assert.equal(wasmWord(e,'sods_work',49),BigInt(grant===terminal));
    if(grant!==0) {
      assert.equal(u64(owner.context().gpr[8]!),0n);
      assert.equal(u64(owner.context().gpr[9]!),2n*BigInt(laps));
      assert.equal(owner.context().rflags&0x8d5n,image.native.stdout.readBigUInt64LE(32)&0x8d5n);
    }
    assert.equal(owner.run(terminal-grant).code,0);
    assert.equal(owner.context().pc,image.symbols.get('done'));
    assert.equal(owner.work().retired,BigInt(start.length+terminal));
    assert.equal(wasmWord(e,'sods_work',47),grant===terminal-1?2n:1n);
    assert.equal(wasmWord(e,'sods_work',48),BigInt(terminal));
    assert.equal(wasmWord(e,'sods_work',49),1n);
    assert.equal(wasmWord(e,'sods_work',50),0n);
    assert.equal(owner.run(100).exit,37);
    assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
  }
});

const weightReport = [
  'pushfq','push %rcx','push %r14','push %r13','push %r9','push %r8',
  'mov %rsp,%rsi','mov $48,%edx','mov $1,%edi','mov $1,%eax','syscall',
  'mov $37,%edi','mov $60,%eax','syscall',
];
const weightProgram = (laps: number, high = false, complement = false, changesInput = false) => {
  const start=['nop','movabs $'+(high?1n<<63n:0n)+',%r8','mov $-4,%r9',
    'movabs $9223372036854775808,%r10','mov $-6,%r13','mov $1,%r14',
    'mov $'+laps+',%ecx','jmp h0'];
  const steps=['add %r10,%r8','add $1,%r14','cmp %r14,%r8',
    complement?'jae h6':'jb h6','add $7,%r9',
    changesInput?'add $1,%r14':'add $11,%r13','dec %rcx','jnz h0'];
  const short=(i: number)=>(Number(high)+i)%2!==Number(complement);
  const text=[...start,...steps.flatMap((op,i)=>['h'+i+':',op]),'done:',...weightReport].join('\n');
  return {start,steps,short,text};
};

test('opposite returning arms use one weighted paid prefix and exact flags', async t => {
  const watch=captureDirect(t);
  for(const [laps,high,complement,changesInput] of [
    [4,false,false,false],[4,true,false,false],[5,false,true,false],[5,true,true,false],
    [4,false,false,true], // The arm now changes the next comparison. No weighted proof.
  ] as const) {
    const {start,steps,short,text}=weightProgram(laps,high,complement,changesInput);
    const image=await assemble(text);
    assert.ifError(image.native.error);
    assert.equal(image.native.status,37);
    const path:number[]=[];
    const departures:number[]=[];
    for(let i=0;i<laps;++i){
      if(short(i)) { departures.push(path.length+4); path.push(0,1,2,3,6,7); }
      else path.push(0,1,2,3,4,5,6,7);
    }
    const terminal=path.length;
    const wantedDepartures=(q:number)=>BigInt(Number(q===terminal)+
      (changesInput?departures.filter(rank=>rank<=q).length:0));
    for(let q=0;q<=terminal;++q) {
      const nativePrefix=path.slice(0,q).flatMap(i=>steps[i]!.startsWith('j')
        ?[steps[i]!.split(' ')[0]+' 1f','1:']:[steps[i]!]);
      const oracle = await prefixOutput([...start.slice(0,-1),...nativePrefix,...weightReport].join('\n'));
      const stdout:Buffer[]=[];
      const owner=bootDirect(module,image.bytes,(fd,bytes)=>{
        assert.equal(fd,1);stdout.push(Buffer.from(bytes));return bytes.length;
      });
      owner.enableEntry();
      owner.linkedEntries();
      const e=watch.owner();
      assert.equal(owner.run(start.length).code,0);
      // Admission is lazy. A zero budget has no checked binding yet.
      assert.equal(owner.run(q).code,0);
      if (!changesInput && q > 0 && q < terminal) assert.equal(owner.nextGrant(), terminal - q);
      const live=owner.context();
      assert.equal(live.pc,image.symbols.get(q===terminal?'done':'h'+path[q]));
      for(const [i,r] of [8,9,13,14,1].entries()) {
        assert.equal(u64(live.gpr[r]!),oracle.readBigUInt64LE(8*i));
      }
      assert.equal(live.rflags&0x8d5n,oracle.readBigUInt64LE(40)&0x8d5n);
      assert.equal(owner.work().retired,BigInt(start.length+q));
      assert.equal(wasmWord(e,'sods_work',48),BigInt(q));
      assert.equal(wasmWord(e,'sods_work',49),wantedDepartures(q));
      assert.equal(owner.run(terminal-q).code,0);
      assert.equal(owner.context().pc,image.symbols.get('done'));
      assert.equal(owner.work().retired,BigInt(start.length+terminal));
      assert.equal(wasmWord(e,'sods_work',48),BigInt(terminal));
      assert.equal(wasmWord(e,'sods_work',49),wantedDepartures(terminal));
      assert.equal(wasmWord(e,'sods_work',50),0n);
      if(!changesInput) assert.equal(wasmWord(e,'sods_work',47),q===0||q===terminal?1n:2n);
      assert.equal(owner.run(100).exit,37);
      assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
    }
    const run=await openDirect(module);
    const stdout:Buffer[]=[];
    assert.equal(await run(image.bytes,(fd,bytes)=>{
      assert.equal(fd,1);stdout.push(Buffer.from(bytes));return bytes.length;
    }),37);
    assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
    assert.equal(wasmWord(watch.owner(),'sods_work',48),BigInt(terminal));
    assert.equal(wasmWord(watch.owner(),'sods_work',49),wantedDepartures(terminal));
  }
});

test('a million alternating weighted laps do not redispatch at each join', async t => {
  const watch=captureDirect(t);
  const laps=1_048_889;
  const shortCount=Math.floor(laps/2);
  const paid=8*laps-2*shortCount;
  const {start,text}=weightProgram(laps);
  const image=await assemble(text);
  assert.ifError(image.native.error);
  assert.equal(image.native.status,37);
  assert.equal(image.native.stdout.readBigUInt64LE(8),u64(-4n+7n*BigInt(laps-shortCount)));
  assert.equal(image.native.stdout.readBigUInt64LE(16),u64(-6n+11n*BigInt(laps-shortCount)));
  for(const [first,landing] of [[0,'h0'],[12,'h6'],[paid-1,'h7'],[paid,'done']] as const) {
    const stdout:Buffer[]=[];
    const owner=bootDirect(module,image.bytes,(fd,bytes)=>{
      assert.equal(fd,1);stdout.push(Buffer.from(bytes));return bytes.length;
    });
    owner.enableEntry();
    owner.linkedEntries();
    const e=watch.owner();
    assert.equal(owner.run(start.length).code,0);
    assert.equal(owner.nextGrant(), 0); // first instruction is still unfunded
    assert.equal(owner.run(first).code,0);
    if (first > 0 && first < paid) assert.equal(owner.nextGrant(), paid - first);
    assert.equal(owner.context().pc,image.symbols.get(landing));
    assert.equal(owner.work().retired,BigInt(start.length+first));
    assert.equal(wasmWord(e,'sods_work',48),BigInt(first));
    assert.equal(wasmWord(e,'sods_work',49),BigInt(first===paid));
    assert.equal(owner.run(paid-first).code,0);
    assert.equal(owner.context().pc,image.symbols.get('done'));
    assert.equal(owner.work().retired,BigInt(start.length+paid));
    assert.equal(wasmWord(e,'sods_work',47),first===0||first===paid?1n:2n);
    assert.equal(wasmWord(e,'sods_work',48),BigInt(paid));
    assert.equal(wasmWord(e,'sods_work',49),1n);
    assert.equal(wasmWord(e,'sods_work',50),0n);
    assert.equal(owner.context().rflags&0x8d5n,image.native.stdout.readBigUInt64LE(40)&0x8d5n);
    assert.equal(owner.run(100).exit,37);
    assert.deepEqual(Buffer.concat(stdout),image.native.stdout);
  }
});

test('an affine guard skips a million laps while the unobserved register doubles', async t => {
  const watch = captureDirect(t);
  const laps = 1_048_889;
  let target = 0n;
  for (let j = 0; j < laps; j++) target = u64(5n * target + 1n);
  const start = ['nop', 'xor %r8d,%r8d', 'mov $1,%r9d', `movabs $${target},%r12`, 'jmp head'];
  const body = ['imul $5,%r8,%r8', 'add $1,%r8', 'add %r9,%r9', 'cmp %r12,%r8', 'jne head'];
  const report = ['pushfq', 'push %r9', 'push %r8', 'mov %rsp,%rsi',
    'mov $24,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall'];
  const image = await assemble([...start, 'head:', ...body, 'done:', ...report].join('\n'));
  assert.equal(image.native.status, 37);
  assert.equal(image.native.stdout.readBigUInt64LE(0), target);
  assert.equal(image.native.stdout.readBigUInt64LE(8), 0n);
  const total = laps * body.length;
  for (const split of [0, 1, 63, 641, total-6, total-1, total]) {
    const chunks: Buffer[] = [];
    const owner = bootDirect(module, image.bytes, (_, b) => { chunks.push(Buffer.from(b)); return b.length; });
    owner.enableEntry();
    owner.linkedEntries();
    const e = watch.owner();
    assert.equal(owner.run(start.length).code, 0);
    assert.equal(owner.context().pc, image.symbols.get('head'));
    assert.equal(owner.run(split).code, 0);
    assert.equal(wasmWord(e, 'sods_work', 48), BigInt(split));
    assert.equal(owner.run(total-split).code, 0);
    assert.equal(owner.context().pc, image.symbols.get('done'));
    assert.equal(wasmWord(e, 'sods_work', 48), BigInt(total));
    assert.equal(wasmWord(e, 'sods_work', 49), 1n);
    assert.equal(wasmWord(e, 'sods_work', 9), 0n);
    assert.equal(owner.run(100).exit, 37);
    assert.deepEqual(Buffer.concat(chunks), image.native.stdout);
  }
});

test('one checked lap covers mixed widths, repeated runs, products, LEA and signed flags', async t => {
  const watch = captureDirect(t);
  const report = [
    'pushfq', 'push %rcx', 'push %r11', 'push %r10', 'push %r9', 'push %r8',
    'mov %rsp,%rsi', 'mov $48,%edx', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
    'mov $37,%edi', 'mov $60,%eax', 'syscall',
  ];
  const cases = [
    // Reading the destination at 64 bits after crossing zero at 32 bits
    // forces a real lap at the truncation, then allows another jump.
    {laps: 8193, body: ['inc %r8d','add %r8,%r9','dec %ecx','jnz head']},
    {laps: 8193, body: ['lea 1(%r8,%r8,4),%r8', 'add %r9,%r9', 'nop', 'dec %ecx','test %ecx,%ecx','jne head']},
    {laps: 8193, body: ['mov %r8,%r11','imul %r8,%r11','imul %r8,%r11','add %r11,%r10',
      'inc %r8','dec %rcx','jnz head']},
    {laps: 8193, body: ['add %r8,%r9', 'sub $1,%ecx', 'jns head'], count: 8192},
    {laps: 8193, body: ['add %r8,%r9', 'dec %ecx', 'jg head']},
    {laps: 8193, body: ['sub $1,%ecx', 'test %ecx,%ecx', 'jg head']},
    {laps: 129, body: [...Array<string>(257).fill('add $3,%r10d'), 'add %r9,%r9', 'dec %rcx', 'jnz head']},
  ];
  for (const {laps, body, count} of cases) {
    const start = ['nop', 'mov $-7,%r8', 'mov $3,%r9', 'mov $0,%r10', 'mov $9,%r11',
      'mov $' + (count ?? laps) + ',%ecx', 'jmp head'];
    const image = await assemble([...start, 'head:', ...body, 'done:', ...report].join('\n'));
    assert.equal(image.native.status, 37);
    const total = laps * body.length;
    for (const split of [0, 1, body.length-1, 7*body.length+1, total-1, total]) {
      const chunks: Buffer[] = [];
      const owner = bootDirect(module, image.bytes, (_, b) => { chunks.push(Buffer.from(b)); return b.length; });
      owner.enableEntry();
      owner.linkedEntries();
      const e = watch.owner();
      assert.equal(owner.run(start.length).code, 0);
      assert.equal(owner.context().pc, image.symbols.get('head'));
      assert.equal(owner.run(split).code, 0);
      assert.equal(wasmWord(e, 'sods_work', 48), BigInt(split));
      assert.equal(owner.run(total-split).code, 0);
      assert.equal(owner.context().pc, image.symbols.get('done'));
      assert.equal(wasmWord(e, 'sods_work', 48), BigInt(total));
      assert.equal(wasmWord(e, 'sods_work', 49), 1n);
      assert.equal(owner.run(100).exit, 37);
      assert.deepEqual(Buffer.concat(chunks), image.native.stdout);
    }
  }
});

test('a loop-invariant multiplier is read again on reentry to the same checked code', async t => {
  const watch = captureDirect(t);
  const laps = 131073;
  const start = ['nop', 'mov $3,%r8', 'mov $5,%r12', 'mov $2,%r9d', 'mov $' + laps + ',%ecx', 'jmp head'];
  const body = ['imul %r12,%r8', 'inc %r8', 'dec %ecx', 'jne head'];
  const reset = ['dec %r9d', 'jz done', 'mov $9,%r12', 'mov $' + laps + ',%ecx', 'jmp head'];
  const report = ['push %r8', 'mov %rsp,%rsi', 'mov $8,%edx', 'mov $1,%edi', 'mov $1,%eax',
    'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall'];
  const image = await assemble([...start, 'head:', ...body, 'reset:', ...reset, 'done:', ...report].join('\n'));
  assert.equal(image.native.status, 37);
  const chunks: Buffer[] = [];
  const owner = bootDirect(module, image.bytes, (_, b) => { chunks.push(Buffer.from(b)); return b.length; });
  owner.enableEntry();
  owner.linkedEntries();
  const e = watch.owner();
  const total = laps * body.length;
  for (const [pass, prologue] of [start, reset].entries()) {
    assert.equal(owner.run(prologue.length).code, 0);
    assert.equal(owner.context().pc, image.symbols.get('head'));
    assert.equal(owner.run(total).code, 0);
    assert.equal(owner.context().pc, image.symbols.get('reset'));
    assert.equal(wasmWord(e, 'sods_work', 48), BigInt((pass+1)*total));
    assert.equal(wasmWord(e, 'sods_work', 49), BigInt(pass+1));
  }
  assert.equal(owner.run(100).exit, 37);
  assert.deepEqual(Buffer.concat(chunks), image.native.stdout);
});

test('one scheduled interval covers the remaining coupled recurrence with either counter width', async t => {
  const watch = captureDirect(t);
  const run = await openDirect(module);
  for (const counter of ['ecx', 'rcx']) {
    const fixture = await assemble([
      'mov $1,%rax', 'mov $2,%rbx', 'mov $3,%rdx', 'mov $4,%r8', 'mov $42000000,%ecx',
      'head:', 'add %rbx,%rax', 'add %rdx,%rbx', 'add %r8,%rdx', 'add %rax,%r8',
      'dec %' + counter, 'jnz head', ...report,
    ].join('\n'));
    assert.equal(fixture.native.status, 37);
    const output: Buffer[] = [];
    assert.equal(await run(fixture.bytes, (fd, bytes) => {
      assert.equal(fd, 1);
      output.push(Buffer.from(bytes));
      return bytes.length;
    }), 37);
    assert.deepEqual(Buffer.concat(output), fixture.native.stdout);
    const e = watch.owner();
    assert.equal(wasmWord(e, 'sods_work', 48), 252_000_000n);
    assert.ok(wasmWord(e, 'sods_work', 47) <= 2n, 'initial grant and remaining interval');
    assert.equal(wasmWord(e, 'sods_work', 9), 0n);
  }
});

test('a scheduling hint does not spend work or override the next explicit cut', async () => {
  const fixture = await assemble(image(1003n));
  assert.equal(fixture.native.status, 37);
  const make = () => {
    const owner = bootDirect(module, fixture.bytes, () => assert.fail('unfunded output'));
    owner.enableEntry();
    owner.linkedEntries();
    assert.equal(owner.run(8).code, 0);
    return owner;
  };
  const whole = make();
  const split = make();
  let remaining = 4 * 1002;
  for (const budget of [0, 819, 23, 1408, 635]) {
    const before = split.context();
    const work = split.work();
    assert.equal(split.nextGrant(), remaining);
    assert.deepEqual(split.context(), before);
    assert.deepEqual(split.work(), work);
    assert.equal(split.run(budget).code, 0);
    remaining -= budget;
    assert.equal(split.executionUnits(), 4016n - BigInt(remaining));
  }
  assert.equal(whole.run(4008).code, 0);
  assert.equal(split.run(remaining).code, 0);
  assert.equal(split.context().pc, fixture.symbols.get('end'));
  assert.deepEqual(split.context(), whole.context());
  assert.equal(split.executionUnits(), whole.executionUnits());
});

test('quadratic order offers the exact boundary from each interior PC', async t => {
  const watch = captureDirect(t);
  const n = 1_048_889;
  const initial = ['nop', 'xor %r8d,%r8d', 'xor %r9d,%r9d', `movabs $${n*n},%r13`, `mov $${n+11},%ecx`, 'jmp head'];
  const body = ['inc %r8', 'mov %r8,%r9', 'imul %r8,%r9', 'cmp %r13,%r9', 'jae done', 'dec %rcx', 'jnz head'];
  const f = await assemble([...initial, 'head:', ...body, 'done:', ...orderedReport].join('\n'));
  assert.ifError(f.native.error);
  assert.equal(f.native.status, 37);
  assert.equal(f.native.stdout.readBigUInt64LE(), BigInt(n));
  assert.equal(f.native.stdout.readBigUInt64LE(8), BigInt(n)**2n);
  const units = n*body.length-2;
  for (let i = 0; i < body.length; i++) {
    const output: Buffer[] = [];
    const owner = bootDirect(module, f.bytes, (_, b) => { output.push(Buffer.from(b)); return b.length; });
    owner.enableEntry();
    owner.linkedEntries();
    const first = body.length+i;
    assert.equal(owner.run(initial.length).code, 0);
    assert.equal(owner.run(first).code, 0);
    const state = owner.context();
    assert.equal(owner.nextGrant(), units-first);
    assert.deepEqual(owner.context(), state);
    assert.equal(owner.run(units-first-1).code, 0);
    assert.equal(owner.context().rflags & 0x8d5n, f.native.stdout.readBigUInt64LE(32) & 0x8d5n);
    assert.equal(wasmWord(watch.owner(), 'sods_work', 49), 0n);
    assert.equal(owner.run(1).code, 0);
    assert.equal(owner.context().pc, f.symbols.get('done'));
    assert.equal(owner.executionUnits(), BigInt(initial.length+units));
    assert.equal(wasmWord(watch.owner(), 'sods_work', 48), BigInt(units));
    assert.equal(wasmWord(watch.owner(), 'sods_work', 49), 1n);
    assert.equal(owner.run(40).exit, 37);
    assert.deepEqual(Buffer.concat(output), f.native.stdout);
    owner.discard();
  }
});

test('a checked prefix survives hidden drift but never a changed guard input', async t => {
  const watch = captureDirect(t);
  const n = 20_003;
  const init = ['nop', 'xor %r9d,%r9d', 'mov $2,%r13d'];
  const enter = ['mov $5,%r8d', `mov $${n},%ecx`, 'jmp head'];
  const body = ['imul $3,%r8,%r8', 'inc %r9', 'cmp $2,%r8', 'jb done', 'dec %rcx', 'jnz head'];
  const change = ['xor %r8d,%r8d', `mov $${n},%ecx`, 'jmp head'];
  const f = await assemble([...init, 'restart:', ...enter, 'head:', ...body,
    'dec %r13d', 'jnz restart', ...change, 'done:', ...orderedReport].join('\n'));
  assert.ifError(f.native.error);
  assert.equal(f.native.status, 37);
  const output: Buffer[] = [];
  const owner = bootDirect(module, f.bytes, (_, b) => { output.push(Buffer.from(b)); return b.length; });
  owner.enableEntry();
  owner.linkedEntries();
  const units = n*body.length;
  assert.equal(owner.run(init.length+enter.length).code, 0);
  for (let pass = 1; pass <= 2; pass++) {
    assert.equal(owner.context().pc, f.symbols.get('head'));
    assert.equal(owner.nextGrant(), pass === 1 ? 0 : units);
    assert.equal(owner.run(units).code, 0);
    assert.equal(owner.context().gpr[9], BigInt(pass*n));
    assert.equal(owner.run(2+(pass === 1 ? enter : change).length).code, 0);
  }
  assert.equal(owner.context().pc, f.symbols.get('head'));
  assert.equal(owner.nextGrant(), 0);
  assert.equal(owner.run(4).code, 0);
  assert.equal(owner.context().pc, f.symbols.get('done'));
  assert.equal(wasmWord(watch.owner(), 'sods_work', 48), BigInt(2*units+4));
  assert.equal(owner.run(40).exit, 37);
  assert.deepEqual(Buffer.concat(output), f.native.stdout);
});

test('the observed graph and checked entry agree through the final short and long arms', async () => {
  const laps = 1 << 20;
  const {start, text} = weightProgram(laps);
  const fixture = await assemble(text, false, false);
  const checked = bootDirect(module, fixture.bytes, () => assert.fail('unexpected I/O'));
  const graph = bootDirect(module, fixture.bytes, () => assert.fail('unexpected I/O'));
  try {
    checked.enableEntry();
    checked.linkedEntries();
    for (const cpu of [checked, graph]) assert.equal(cpu.run(start.length).code, 0);
    const total = 7 * laps;
    for (const paid of [1, 7, 12, ...Array.from({length: 16}, (_, i) => total - 15 + i)]) {
      for (const cpu of [checked, graph]) {
        const target = BigInt(start.length + paid);
        while (cpu.work().units < target) {
          const result = cpu.run(Number(target - cpu.work().units));
          if (result.code === 6) assert(await cpu.compilePending());
          else assert.equal(result.code, 0);
        }
        assert.equal(cpu.work().units, target);
        assert.equal(cpu.work().retired, target);
      }
      const a = graph.context(), b = checked.context();
      assert.equal(a.pc, b.pc);
      assert.equal(a.rflags & 0x8d5n, b.rflags & 0x8d5n);
      assert.deepEqual(a.gpr, b.gpr);
    }
    assert.equal(graph.context().pc, fixture.symbols.get('done'));
    assert(graph.work().compiledRetired > BigInt(total - 8192));
  } finally {
    checked.discard();
    graph.discard();
  }
});
