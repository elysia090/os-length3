// One record in, one 64-bit observation out. All kernels use the same
// driver, memory contract, Linux comparison and interruption points.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';
import {instantiate, STOP, type Engine} from '../../src/sdk/engine.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {mappedSpace} from './mapped-support.ts';
import {assemble, module, type Fixture} from './support.ts';
import {captureDirect, wasmMemory, wasmNumber} from './startup-observation.ts';

function words(xs: bigint[]) {
  const bytes = Buffer.alloc(8 * xs.length);
  xs.forEach((x, i) => bytes.writeBigUInt64LE(x, 8 * i));
  return bytes;
}

interface Example {
  name: string;
  input: Buffer;
  expected: Buffer;
  code: string;
}

function example(name: string, input: bigint[], result: (n: bigint) => bigint, code: string): Example {
  return {name, input: words(input), expected: words(input.map(result)), code};
}

const top = 1n << 63n;
const max = 2n * top - 1n;
const examples: Example[] = [
  example('polynomial sum of squares', [0n, 1n, 2n, 7n, 23n], n => n*(n+1n)*(2n*n+1n)/6n, `
    xor %eax,%eax
    test %r8,%r8
    jz store
  sum:
    mov %r8,%r9
    imul %r8,%r9
    add %r9,%rax
    dec %r8
    jnz sum`),
  example('three periodic phases', [0n, 1n, 2n, 3n, 19n, 20n, 21n], n => 11n*(1n+n%3n), `
    mov $11,%eax
    mov $22,%r9d
    mov $33,%r10d
    test %r8,%r8
    jz store
  rotate:
    mov %rax,%r11
    mov %r9,%rax
    mov %r10,%r9
    mov %r11,%r10
    dec %r8
    jnz rotate`),
  example('2-adic valuation capped at 64', [0n, 1n, 12n, 40n, 1n<<32n, top, max],
    n => n === 0n ? 64n : BigInt((n & -n).toString(2).length - 1), `
    mov $64,%eax
    test %r8,%r8
    jz store
    bsf %r8,%rax`),
  example('shift and population count', [0n, 7n, 8n, 117n, 0xaaaa5555n, top, max],
    n => BigInt((n / 8n).toString(2).replaceAll('0','').length), `
    shr $3,%r8
    popcnt %r8,%rax`),
  example('variable length threshold branch', [0n, 1n, 3n, 4n, 5n, 21n],
    n => n + (n > 3n ? 7n*(n-3n) : 0n), `
    xor %eax,%eax
    test %r8,%r8
    jz store
  threshold:
    cmp $4,%r8
    jb short
    add $7,%rax
  short:
    inc %rax
    dec %r8
    jnz threshold`),
  example('subtractive Euclidean algorithm',
    [[0,0], [0,5], [11,0], [9,9], [48,18], [18,48], [34,55], [31,1]]
      .map(([a,b]) => (BigInt(a!)<<32n) | BigInt(b!)), n => {
      let a = n >> 32n, b = n & 0xffffffffn;
      while (b) [a,b] = [b,a%b];
      return a;
    }, `
    mov %r8d,%eax
    shr $32,%r8
    jz store
    test %rax,%rax
    jnz compare
    mov %r8,%rax
    jmp store
  compare:
    cmp %r8,%rax
    je store
    jb smaller
    sub %r8,%rax
    jmp compare
  smaller:
    sub %rax,%r8
    jmp compare`),
  {
    name: 'quote scanner with escapes and an open tail',
    input: Buffer.from('a"b\\"c"d""e"\\\\f'),
    // State after each byte, including the escaped quote and escaped slash.
    expected: words([0n,1n,1n,1n,1n,1n,0n,0n,1n,0n,0n,1n,1n,1n,1n]),
    code: `
    test %ebx,%ebx
    jz normal
    xor %ebx,%ebx
    jmp emit
  normal:
    cmp $92,%r8b
    jne quote
    mov $1,%ebx
    jmp emit
  quote:
    cmp $34,%r8b
    jne emit
    xor $1,%r15d
  emit:
    mov %r15d,%eax`,
  },
  {
    name: 'Gray code counter across wrap',
    input: words([0n,1n,1n,1n,1n,1n,1n,1n,1n,max-8n,1n,1n]),
    expected: words([0n,1n,3n,2n,6n,7n,5n,4n,12n,top,0n,1n]),
    code: `
    add %r8,%r15
    mov %r15,%rax
    shr %rax
    xor %r15,%rax`,
  },
];

async function program(ex: Example, external: boolean) {
  const n = ex.expected.length / 8;
  const width = ex.input.length / n;
  assert.ok(width === 1 || width === 8);
  const f = await assemble(`
    ${external ? `lea input(%rip),%rsi
    mov $${ex.input.length},%edx
    xor %edi,%edi
  receive:
    xor %eax,%eax
    syscall
    test %rax,%rax
    jle bad
    add %rax,%rsi
    sub %rax,%rdx
    jnz receive` : ''}
    lea input(%rip),%r12
    lea output(%rip),%r13
    xor %ebx,%ebx
    xor %r15d,%r15d
    xor %r14d,%r14d
  load:
    ${width === 1 ? 'movzbl (%r12,%r14),%r8d' : 'mov (%r12,%r14,8),%r8'}
    ${ex.code}
  store:
    mov %rax,(%r13,%r14,8)
    inc %r14
    cmp $${n},%r14
    jne load
    mov %r13,%rsi
    mov $${ex.expected.length},%edx
    mov $1,%edi
  send:
    mov $1,%eax
    syscall
    test %rax,%rax
    jle bad
    add %rax,%rsi
    sub %rax,%rdx
    jnz send
    mov $1,%eax
    mov $2,%edi
    lea marker(%rip),%rsi
    mov $1,%edx
    syscall
    mov $37,%edi
    jmp finish
  bad:
    mov $99,%edi
  finish:
    mov $60,%eax
    syscall
  .data
    .byte 0x5a
  input: ${external ? `.fill ${ex.input.length},1,0xa5` : `.byte ${ex.input.join(',')}`}
  marker: .byte 0x7e
  output: .fill ${ex.expected.length},1,0xa5
    .byte 0x5a`, false, true, external ? ex.input : undefined);
  assert.ifError(f.native.error);
  assert.equal(f.native.status, 37);
  assert.deepEqual(f.native.stdout, ex.expected);
  assert.deepEqual(f.native.stderr, Buffer.of(0x7e));
  return f;
}

type Snapshot = {cpu: ReturnType<Engine['context']>; output: Buffer; writes: [number,Buffer][]};

// One-unit execution records every architectural cut. At each real store
// check that exactly one new word became visible, including both canaries.
async function direct(ex: Example, f: Fixture, observe: () => WebAssembly.Exports, grants: number[],
                      reference?: Map<bigint,Snapshot>) {
  const writes: [number,Buffer][] = [];
  const owner = bootDirect(module, f.bytes, (fd, bytes) => {
    writes.push([fd, Buffer.from(bytes)]);
    return bytes.length;
  });
  if (reference) owner.enableEntry();
  owner.linkedEntries();
  const e = observe();
  const output = f.symbols.get('output')!;
  const expected = Buffer.concat([Buffer.of(0x7e), Buffer.alloc(ex.expected.length,0xa5), Buffer.of(0x5a)]);
  const ptr = wasmNumber(e, 'sods_program_address', output-1n, BigInt(expected.length), 4);
  assert.notEqual(ptr, -1);
  const history = new Map<bigint,Snapshot>();
  let stored = 0;
  for (let i = 0; i < 5000; i++) {
    const pc = owner.context().pc;
    const budget = grants[i % grants.length]!;
    const before = owner.executionUnits();
    const stop = owner.run(budget);
    const paid = owner.executionUnits();
    assert.ok(paid - before <= BigInt(budget) && paid >= before);
    assert.equal(owner.work().retired, paid);
    const snapshot = {cpu: owner.context(), writes: writes.slice(),
      output: Buffer.from(new Uint8Array(wasmMemory(e).buffer, ptr >>> 0, expected.length))};
    if (reference) {
      assert.deepEqual(snapshot, reference.get(paid), `cut ${paid}`);
    } else {
      if (pc === f.symbols.get('store') && paid > before) {
        ex.expected.copy(expected, stored+1, stored, stored+8);
        stored += 8;
      }
      assert.deepEqual(snapshot.output, expected);
      history.set(paid, snapshot);
    }
    if (stop.code === STOP.compile) {
      assert.ok(await owner.compilePending());
    } else if (stop.code === STOP.exit) {
      assert.equal(stop.exit, 37);
      assert.deepEqual(writes, [[1, f.native.stdout], [2, f.native.stderr]]);
      assert.deepEqual(snapshot.output.subarray(1,-1), ex.expected);
      owner.discard();
      return history;
    } else {
      assert.equal(stop.code, STOP.budget, `at 0x${pc.toString(16)}`);
      assert.equal(paid - before, BigInt(budget));
    }
  }
  assert.fail('execution did not finish');
}


for (const ex of examples) {
  test(ex.name + ' at every instruction, irregular cuts and a whole grant', async t => {
    const f = await program(ex, false);
    const watch = captureDirect(t);
    const trace = await direct(ex, f, watch.owner, [1]);
    await direct(ex, f, watch.owner, [1], trace);
    await direct(ex, f, watch.owner, [1, 0, 3, 7, 29, 2, 53], trace);
    await direct(ex, f, watch.owner, [0xffff_ffff], trace);
    const launch = await openDirect(module);
    const writes: [number, Buffer][] = [];
    assert.equal(await launch(f.bytes, (fd, bytes) => {
      writes.push([fd, Buffer.from(bytes)]);
      return bytes.length;
    }), 37);
    assert.deepEqual(writes, [[1, f.native.stdout], [2, f.native.stderr]]);
  });
}
type Mode = 'full' | 'short' | 'eof' | 'error' | 'deny-load' | 'deny-store';
type Access = ['read' | 'write', bigint, bigint];

// Observe only data transfers granted by the OS. Instruction fetches and
// permission probes are separate operations in the mapped-memory contract.
async function external(ex: Example, f: Fixture, mode: Mode, budget: number) {
  const {space, entry, stack} = mappedSpace(f.bytes);
  const input = f.symbols.get('input')!, output = f.symbols.get('output')!;
  const width = BigInt(8 * ex.input.length / ex.expected.length);
  const denied = mode === 'deny-load' ? input + width : mode === 'deny-store' ? output + 8n : undefined;
  const expected: Access[] = [], actual: Access[] = [];
  const owner = instantiate(module, () => assert.fail('external syscall bypassed its owner'));
  function begin(kind: 'read' | 'write', at: bigint, n: bigint) {
    if (at === denied) return false;
    actual.push([kind, at, n]);
    return kind === 'read' ? space.beginRead(at,n) : space.beginWrite(at,n);
  }
  owner.mapped({
    ...space,
    permits: (at,n,access) => at !== denied && space.permits(at,n,access),
    beginRead: (at,n) => begin('read',at,n),
    beginWrite: (at,n) => begin('write',at,n),
  }, entry, stack, () => {});
  const data = (at: bigint, length: number) => Buffer.from(space.memory.buffer, Number(at), length);
  const sent: Buffer[] = [];
  let received = 0, written = 0, marker = false, failed = false;
  for (let i = 0; i < 5000; i++) {
    const before = owner.executionUnits();
    const pc = owner.context().pc;
    const stop = owner.run(budget);
    const paid = owner.executionUnits();
    assert.ok(paid >= before && paid - before <= BigInt(budget));
    if (stop.code === 2) {
      assert.ok(denied !== undefined);
      assert.equal(stop.fault, denied);
      assert.equal(stop.pc, f.symbols.get(mode === 'deny-load' ? 'load' : 'store'));
      assert.equal(paid, owner.work().retired + 1n, 'faulting access is attempted once');
      assert.deepEqual(actual, expected);
      assert.deepEqual(data(output,ex.expected.length),
        Buffer.concat([ex.expected.subarray(0,8), Buffer.alloc(ex.expected.length-8,0xa5)]));
      assert.equal(written, 0);
      owner.discard();
      return;
    }
    assert.equal(paid, owner.work().retired);
    if (stop.code === STOP.compile) {
      assert.ok(await owner.compilePending());
      continue;
    }
    if (stop.code === STOP.budget) {
      assert.equal(paid - before, BigInt(budget));
      if (budget === 1 && (pc === f.symbols.get('load') || pc === f.symbols.get('store'))) {
        const load = pc === f.symbols.get('load');
        const record = owner.register(14);
        const j = Number(record);
        const value = width === 1n ? BigInt(ex.input[j]!) : ex.input.readBigUInt64LE(8*j);
        assert.deepEqual(actual.at(-1), load
          ? ['read', input + record*width, width] : ['write', output + record*8n, 8n]);
        if (load) assert.equal(BigInt.asUintN(64,owner.register(8)), value);
        else assert.equal(data(output+record*8n,8).readBigUInt64LE(), ex.expected.readBigUInt64LE(8*j));
      }
      continue;
    }
    assert.equal(stop.code, STOP.syscall, `${mode} at 0x${pc.toString(16)}`);
    const call = owner.syscall(() => {});
    const [fd, ptr, count] = call.args;
    assert.deepEqual(actual, expected);
    assert.equal(owner.run(0).code, STOP.syscall);
    assert.equal(owner.executionUnits(), paid);
    if (call.number === 60n) {
      assert.equal(denied, undefined);
      assert.equal(fd, failed ? 99n : 37n);
      assert.equal(marker, !failed);
      assert.equal(failed, mode === 'eof' || mode === 'error');
      assert.equal(received, mode === 'eof' ? 3 : ex.input.length);
      assert.deepEqual(data(input-1n,1), Buffer.of(0x5a));
      assert.deepEqual(data(input,received), ex.input.subarray(0,received));
      assert.deepEqual(data(output+BigInt(ex.expected.length),1), Buffer.of(0x5a));
      assert.deepEqual(data(output,ex.expected.length), mode === 'eof'
        ? Buffer.alloc(ex.expected.length,0xa5) : ex.expected);
      assert.deepEqual(Buffer.concat(sent), f.native.stdout.subarray(0,
        mode === 'error' ? 5 : mode === 'eof' ? 0 : ex.expected.length));
      assert.equal(call.exit(Number(fd)).status, Number(fd));
      assert.throws(() => call.memory.check(), /resumed/);
      owner.discard();
      return;
    }
    assert.ok(!failed && !marker);
    if (call.number === 0n) {
      assert.deepEqual([fd,ptr,count], [0n,input+BigInt(received),BigInt(ex.input.length-received)]);
      const n = mode === 'eof' && received ? 0 : Math.min(mode === 'full' ? Infinity : 3, Number(count));
      if (n) {
        expected.push(['write',ptr!,BigInt(n)]);
        call.memory.copyOut(ptr!, ex.input.subarray(received,received+n));
        received += n;
      } else failed = true;
      call.resume(BigInt(n));
      if (received === ex.input.length) {
        for (let j = 0n; j < BigInt(ex.expected.length/8); j++) {
          if (input+j*width === denied) break;
          expected.push(['read', input+j*width, width]);
          if (output+j*8n === denied) break;
          expected.push(['write', output+j*8n, 8n]);
        }
      }
    } else {
      assert.equal(call.number, 1n);
      assert.equal(received, ex.input.length);
      assert.equal(denied, undefined);
      if (written === ex.expected.length) {
        assert.deepEqual([fd,ptr,count], [2n, f.symbols.get('marker'), 1n]);
        expected.push(['read',ptr!,1n]);
        assert.deepEqual(Buffer.from(call.memory.copyIn(ptr!,1)), f.native.stderr);
        marker = true;
        call.resume(1n);
      } else {
        assert.deepEqual([fd,ptr,count], [1n,output+BigInt(written),BigInt(ex.expected.length-written)]);
        if (mode === 'error' && written) {
          failed = true;
          call.resume(-5n);
        } else {
          const n = Math.min(mode === 'full' ? Infinity : 5, Number(count));
          expected.push(['read',ptr!,BigInt(n)]);
          sent.push(Buffer.from(call.memory.copyIn(ptr!,n)));
          written += n;
          call.resume(BigInt(n));
        }
      }
    }
    assert.throws(() => call.memory.check(), /resumed/);
    assert.throws(() => call.resume(0n), /resumed/);
  }
  assert.fail('external execution did not finish');
}

for (const ex of examples) {
  test(ex.name + ' with mapped loads, stores and external I/O', async t => {
    const f = await program(ex, true);
    for (const mode of ['full','short','eof','error','deny-load','deny-store'] as const) {
      await t.test(mode, async () => {
        for (const budget of [1,0xffff_ffff]) await external(ex, f, mode, budget);
      });
    }
  });
}

test('POPCNT reads the operand width and replaces all arithmetic flags', async () => {
  for (const [width, reg, src] of [[2,'r8w','r9w'],[4,'r8d','r9d'],[8,'r8','r9']] as const) {
    for (const value of [0n, 0x8000000100008001n]) {
      const f = await assemble(`
        mov $-1,%r8
        movabs $${value},%r9
        stc
        popcnt %${src},%${reg}
        stc
        popcnt operand(%rip),%${reg}
        mov $37,%edi
        mov $60,%eax
        syscall
        .data
        operand: .quad ${value}`, false, false);
      const {space, entry, stack, traffic} = mappedSpace(f.bytes);
      const owner = instantiate(module, () => assert.fail('no I/O'));
      owner.mapped(space, entry, stack, () => {});
      const n = BigInt.asUintN(8*width,value);
      const result = BigInt(n.toString(2).replaceAll('0','').length);
      const high = width === 2 ? max-0xffffn : 0n;
      for (const fuel of [4,2]) {
        assert.equal(owner.run(fuel).code, STOP.budget);
        assert.equal(owner.context().gpr[8],high | result);
        assert.equal(owner.context().rflags & 0x8d5n, n === 0n ? 0x40n : 0n);
      }
      assert.deepEqual(traffic.read, [[f.symbols.get('operand'),BigInt(width)]]);
      assert.deepEqual(traffic.write, []);
      owner.discard();
    }
  }
});

test('POPCNT requires F3 and rejects LOCK before any memory access', async () => {
  for (const prefix of ['', '0xf2,', '0xf0,0xf3,']) {
    const f = await assemble(`.byte ${prefix}0x0f,0xb8,0x00`, false, false);
    const {space, entry, stack, traffic} = mappedSpace(f.bytes);
    const owner = instantiate(module, () => assert.fail('no I/O'));
    owner.mapped(space, entry, stack, () => {});
    const stop = owner.run(1);
    assert.equal(stop.code, 3);
    assert.equal(stop.pc, entry);
    assert.equal(owner.work().retired, 0n);
    assert.deepEqual(traffic.read, []);
    owner.discard();
  }
});
