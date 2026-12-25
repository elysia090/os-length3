import assert from 'node:assert/strict';
import {test} from 'node:test';
import type {RunResult} from '../../src/sdk/engine.ts';

import {assemble, instantiate, module, report16} from './support.ts';

// Each call loads from another address, so that no proof advances the calls
// and the entry in the middle is one the regions have to serve.
const diamond = `lea datum(%rip),%rsi
mov $10000,%ecx
xor %eax,%eax
call header
mov $1024,%r12d
calls:
mov $2,%ecx
call middle
mov -4096(%rsp,%r12),%r13d
dec %r12d
jnz calls
${report16}
header:
mov (%rsi),%ebx
middle:
test $1,%eax
jz even
add %ebx,%eax
jmp tail
even:
add $1,%eax
tail:
dec %ecx
jnz header
ret
.section .rodata
datum: .long 3`;
test('hot loop executes generated Wasm and agrees with native', async () => {
  const input = await assemble(`mov $20000,%ecx
xor %eax,%eax
stc
loop: inc %eax
dec %ecx
jnz loop
mov %eax,%edi
mov $60,%eax
syscall`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  const hot = r.run(10000);
  assert.equal(hot.code, 6);
  const generated = new WebAssembly.Module(r.pendingModule());
  assert.deepEqual(
      WebAssembly.Module.imports(generated),
      [{module: 'engine', name: 'memory', kind: 'memory'},
       {module: 'engine', name: 'effect', kind: 'function'}]);
  assert.equal(await r.compilePending(), true);
  const stop = r.run(100000);
  assert.equal(stop.code, 1);
  assert.equal(stop.exit, input.native.status);
  assert.equal(stop.flags & 1n, 1n);
  assert(r.work().compiledEntries > 0n);
  assert(r.work().compiledRetired > 10000n);
});

test('compiled loop budgets preserve every instruction prefix', async () => {
  const input = await assemble(`mov $10000,%ecx
xor %eax,%eax
stc
loop: inc %eax
dec %ecx
jnz loop
mov %eax,%edi
mov $60,%eax
syscall`);
  for (let budget = 0; budget < 13; budget++) {
    const a = instantiate(module, (_, b) => b.length),
          b = instantiate(module, (_, b) => b.length);
    a.load(input.bytes);
    b.load(input.bytes);
    assert.equal(a.run(10000).code, 6);
    assert.equal(b.run(10000).code, 6);
    assert.equal(await a.compilePending(), true);
    const av = a.run(budget), bv = b.run(budget);
    assert.equal(av.code, bv.code);
    assert.equal(av.pc, bv.pc);
    assert.equal(av.flags, bv.flags);
    for (let i = 0; i < 16; i++) assert.equal(a.register(i), b.register(i));
    assert.equal(a.work().retired, b.work().retired);
  }
});

test(
    'immutable diamond R1 survives a middle entry; only hot bridge R2 is emitted', async () => {
      const input = await assemble(diamond);
      assert.equal(input.native.status, 37);
      const output: Buffer[] = [];
      const r = instantiate(module, (_, b) => {
        output.push(Buffer.from(b));
        return b.length
      });
      r.load(input.bytes);
      assert.equal(r.run(10000).code, 6);
      const firstBytes = r.pendingModule();
      assert.equal(await r.compilePending(), true);
      const header = input.symbols.get('header'), middle = input.symbols.get('middle');
      assert(header!==undefined && middle!==undefined);
      const first = r.entry(header);
      assert.equal(first.generation, 1n);
      const before = r.work();
      let second: Uint8Array|undefined, stop: RunResult|undefined;
      // 4 setup instructions; 5,000 six-instruction and 5,000 seven-instruction
      // iterations. Stop before RET, independently of tier choice.
      assert.equal(r.run(Number(65004n - r.work().retired)).code, 0);
      assert.equal(r.work().retired, 65004n);
      assert.equal(r.run(4).code, 0);
      assert.equal(r.run(0).pc, middle);
      assert.deepEqual(r.entry(header), first);
      assert.equal(r.work().regionBuilds, 1n);
      const coldMiddle = true;
      assert.equal(r.run(1).code, 0);
      assert.equal(r.work().regionBuilds, 1n);
      for (let i = 0; i < 1000; i++) {
        stop = r.run(8192);
        if (stop.code === 6) {
          second = r.pendingModule();
          assert.equal(r.work().regionBuilds, 2n);
          assert.equal(await r.compilePending(), true);
          assert.equal(r.entry(middle).generation, 1n);
          assert.deepEqual(r.entry(header), first);
          break;
        }
        assert.equal(stop.code, 0);
      }
      assert(coldMiddle);
      assert(second);
      assert(firstBytes.length > second.length);
      assert(r.work().cfgSplits > before.cfgSplits);
      for (let i = 0; i < 1000; i++) {
        stop = r.run(8192);
        if (stop.code !== 0) break;
      }
      assert(stop);
      assert.equal(stop.code,1);
      assert.equal(stop.exit, 37);
      assert.deepEqual(Buffer.concat(output), input.native.stdout);
      assert.deepEqual(r.entry(header), first);
      assert.equal(r.work().regionBuilds, 2n);
      assert.equal(r.work().regionBindings, 2n);
      assert(r.work().handoffs >= 1n);
      assert(r.work().compiledRetired > 20000n);
    });

test('diamond regions preserve every forward and backward finite prefix', async () => {
  const input = await assemble(diamond);
  for (let count = 0; count < 35; count++) {
    const a = instantiate(module, (_, b) => b.length),
          b = instantiate(module, (_, b) => b.length);
    a.load(input.bytes);
    b.load(input.bytes);
    assert.equal(a.run(10000).code, 6);
    assert.equal(b.run(10000).code, 6);
    assert.equal(await a.compilePending(), true);
    const x = a.run(count), y = b.run(count);
    assert.equal(x.code, y.code);
    assert.equal(x.pc, y.pc);
    assert.equal(x.flags, y.flags);
    for (let n = 0; n < 16; n++) assert.equal(a.register(n), b.register(n));
    assert.equal(a.work().retired, b.work().retired);
    assert.equal(a.work().units, b.work().units);
  }
});

test('load/recompile cycles reuse executable table storage', async () => {
  const input = await assemble(`mov $10000,%ecx
header: dec %ecx
jnz header
mov $60,%eax
mov $37,%edi
syscall`.replaceAll('\\n', '\n'));
  const r = instantiate(module, (_, b) => b.length);
  let size;
  for (let i = 0; i < 4; i++) {
    r.load(input.bytes);
    assert.equal(r.resources().loopSlots, 0);
    assert.equal(r.run(10000).code, 6);
    assert.equal(await r.compilePending(), true);
    if (size === undefined) size = r.resources().tableSlots;
    assert.equal(r.resources().tableSlots, size);
    assert.equal(r.resources().loopSlots, 1);
    assert.equal(r.run(100000).exit, 37);
  }
});

test('overlapping instruction starts retain distinct semantics in a warm region', async () => {
  // The second entry is deliberately one byte into MOV's immediate. It is a
  // separate four-NOP instruction stream, not a split of the first decoding.
  const input = await assemble(`xor %ebx,%ebx
mov $10000,%ecx
header:
mov $7,%eax
test $1,%ecx
jz whole
jmp inside
whole:
.byte 0xb8
inside:
.byte 0x90,0x90,0x90,0x90
joined:
add %eax,%ebx
dec %ecx
jnz header
mov %ebx,%eax
${report16}`);
  assert.equal(input.native.status, 37);
  const expected = (5000n * (0x90909090n + 7n)) & 0xffffffffn;
  assert.equal(input.native.stdout.readBigUInt64LE(0), expected);
  const whole=input.symbols.get('whole');
  assert(whole!==undefined);
  assert.equal(input.symbols.get('inside'),whole+1n);

  for (const compile of [false, true]) {
    const chunks: Buffer[] = [];
    const runner = instantiate(module, (_, bytes) => {
      chunks.push(Buffer.from(bytes));
      return bytes.length;
    });
    runner.load(input.bytes);
    assert.equal(runner.run(10000).code, 6);
    if (compile) assert.equal(await runner.compilePending(), true);
    const warm = runner.work();
    assert.equal(runner.run(8192).code, 0);
    const reused = runner.work();
    assert.equal(reused.fetched, warm.fetched);
    assert.equal(reused.decoded, warm.decoded);
    assert.equal(reused.regionBuilds, warm.regionBuilds);
    let stop: RunResult|undefined;
    for (let n = 0; n < 100; n++) {
      stop = runner.run(8192);
      if (stop.code === 6) {
        if (compile) await runner.compilePending();
        continue;
      }
      if (stop.code !== 0) break;
    }
    assert(stop);
    assert.equal(stop.code,1);
    assert.equal(stop.exit,37);
    assert.deepEqual(Buffer.concat(chunks), input.native.stdout);
    if (compile) assert(runner.work().compiledRetired > 10000n);
  }
});

test('same-owner pure register loop publishes flags before each stop, then resumes from that prefix', async () => {
  const input = await assemble(`mov $4096,%r11d
mov $-1,%rax
mov $-1,%rdx
stc
again: adc $0,%rax
inc %rbx
sbb $0,%rdx
dec %r11
jnz again
${report16}`);
  assert.equal(input.native.status,37);
  const compiledOut: Buffer[] = [],residentOut: Buffer[] = [];
  const compiled=instantiate(module,(_,bytes)=>{compiledOut.push(Buffer.from(bytes));return bytes.length;});
  const resident=instantiate(module,(_,bytes)=>{residentOut.push(Buffer.from(bytes));return bytes.length;});
  for(const r of [compiled,resident]){
    r.load(input.bytes);
    assert.equal(r.run(20000).code,6,'the ordinary guest asked to compile its loop');
  }
  assert.equal(await compiled.compilePending(),true);
  const grants=[0,1,0,1,1,1,1,5,6,9,11,3,0,4,10,16,15,17,20];
  let zeroes=0;
  for(const grant of grants){
    const before=compiled.work().retired;
    const a=compiled.run(grant),b=resident.run(grant);
    assert.deepEqual(a,b,'same PC, six flags, exit cause and fault address');
    assert.equal(a.code,0);
    assert.equal(compiled.work().retired,before+BigInt(grant));
    assert.equal(compiled.work().retired,resident.work().retired);
    for(let i=0;i<16;i++)assert.equal(compiled.register(i),resident.register(i),'r'+i);
    if(grant===0)zeroes++;
  }
  assert.equal(zeroes,3);
  assert.ok(compiled.work().compiledRetired>0n);
  assert.equal(resident.work().compiledRetired,0n);
  const a=compiled.run(100000),b=resident.run(100000);
  assert.deepEqual(a,b);assert.equal(a.exit,37);assert.equal(compiled.work().retired,resident.work().retired);
  assert.deepEqual(Buffer.concat(compiledOut),input.native.stdout);
  assert.deepEqual(Buffer.concat(residentOut),input.native.stdout);
});

test('a compiled successor faults before retiring its guarded load', async () => {
  const input = await assemble(`
lea data(%rip),%r8
xor %r13d,%r13d
lea sink(%rip),%r10
jmp *%r10
source: inc %ebx
jmp sink
sink: mov (%r8),%ebx
jmp finish
finish:
inc %r13d
cmp $1,%r13d
jz good
xor %r8d,%r8d
jmp source
good: lea source(%rip),%r10
jmp *%r10
.section .rodata
data: .long 41`);
  assert.equal(input.native.signal, 'SIGSEGV');
  const r = instantiate(module, () => assert.fail('unexpected guest output'));
  r.load(input.bytes);
  r.compileEntries();

  // Visit both compiled entries with a readable pointer before the null load.
  const source = input.symbols.get('source');
  const sink = input.symbols.get('sink');
  assert(source!==undefined && sink!==undefined);
  for (let step = 0; step < 64; step++) {
    const {pc, gpr} = r.context();
    if (pc === source && gpr[13] === 2n) break;
    const stop = r.run(1);
    if (stop.code === 6) assert.equal(await r.compilePending(), true);
    else assert.equal(stop.code, 0);
  }
  const state = r.context();
  assert.equal(state.pc, source);
  assert.equal(state.gpr[13], 2n);
  assert.equal(state.gpr[8], 0n);
  assert.equal(r.entry(source).generation, 1n);
  assert.equal(r.entry(sink).generation, 1n);
  const before = r.work();
  const stop = r.run(7);
  assert.equal(stop.code, 2);
  assert.equal(stop.pc, sink);
  assert.equal(stop.fault, 0n);
  assert.equal(r.register(3), 42n);
  assert.equal(r.work().retired - before.retired, 2n);
  assert.equal(r.work().compiledEntries - before.compiledEntries, 1n);
});

test('a register lap resumes across the two levels of the cursor table', async () => {
  // The first group ends with ADD. The second begins with ADC and ends
  // with DEC. The only possible entry in the third group is JNZ.
  const input = await assemble(`mov $64,%ecx
mov $-1,%rax
mov $7,%rbx
again:
.rept 255
nop
.endr
add %rbx,%rax
adc $1,%rbx
.rept 254
nop
.endr
dec %ecx
jnz again
${report16}`);
  const compiled = instantiate(module, (_, data) => data.length);
  const scalar = instantiate(module, (_, data) => data.length);
  for (const cpu of [compiled, scalar]) {
    cpu.load(input.bytes);
    assert.equal(cpu.run(20000).code, 6);
    assert.equal(cpu.context().pc, input.symbols.get('again'));
  }
  assert(await compiled.compilePending());
  for (const grant of [255, 1, 0, 1, 254, 1, 1, 1, 511, 514, 1027]) {
    const before = compiled.work();
    assert.deepEqual(compiled.run(grant), scalar.run(grant));
    assert.deepEqual(compiled.context(), scalar.context());
    assert.equal(compiled.work().retired, scalar.work().retired);
    assert.equal(compiled.work().compiledRetired - before.compiledRetired, BigInt(grant));
    assert.equal(compiled.work().compiledEntries - before.compiledEntries, grant ? 1n : 0n);
  }
  assert.equal(scalar.work().compiledRetired, 0n);
  assert.equal(compiled.run(40000).exit, input.native.status);
  compiled.discard();
  scalar.discard();
});

test('a full observation window fits the Wasm branch-table limits', async () => {
  const n = 65536;
  const input = await assemble(`mov $7,%eax
mov $9,%ebx
mov $3,%edx
mov $5,%r9
mov $8,%ecx
again:
add %rbx,%rax
add %rdx,%rbx
add %r9,%rdx
add %rax,%r9
.rept ${n-6}
nop
.endr
dec %ecx
jnz again
${report16}`);
  const cpu = instantiate(module, (_, b) => b.length);
  cpu.load(input.bytes);
  assert.equal(cpu.run(4 * n).code, 6);
  assert.equal(cpu.work().emittedInstructions, BigInt(n));
  assert(WebAssembly.validate(cpu.pendingModule()));
  cpu.discard();
});

test('only a long open prefix warrants a new dispatch, before the same unsupported operation', async () => {
  for (const length of [2, 128]) {
    const input = await assemble(`mov $7,%eax
mov $9,%ebx
mov $8192,%ecx
again:
.rept ${length}
add %ebx,%eax
.endr
cmc
dec %ecx
jnz again
xor %eax,%ebx
${report16}`);
    const out: Buffer[] = [];
    const cpu = instantiate(module, (_, b) => {out.push(Buffer.from(b)); return b.length;});
    cpu.load(input.bytes);
    let stop = cpu.run(2000000);
    if (length === 128) {
      assert.equal(stop.code, 6);
      assert(await cpu.compilePending());
      stop = cpu.run(2000000);
      const work = cpu.work();
      assert(work.compiledEntries > 0n);
      assert.equal(work.compiledRetired, 128n * work.compiledEntries);
    } else {
      assert.equal(cpu.work().regionBuilds, 0n);
    }
    assert.equal(stop.exit, 37);
    assert.deepEqual(Buffer.concat(out), input.native.stdout);
    cpu.discard();
  }
});

test('a 512-operation loop keeps guarded reads, stores and flag users in the same grant', async () => {
  const input = await assemble(`mov $96,%ecx
lea data(%rip),%rsi
xor %eax,%eax
mov $5,%ebx
again:
movzbl (%rsi),%edx
movsbq (%rsi),%r8
shl %cl,%r8
imul $-3,%edx,%edx
not %edx
mov %edx,4(%rsi)
cmpl $0,4(%rsi)
cmovnz 4(%rsi),%edx
setg %ah
testb $1,(%rsi)
add %r8,%rax
xor %edx,%ebx
.rept 498
nop
.endr
dec %ecx
jnz again
xor 4(%rsi),%ebx
${report16}
.data
data: .long 0x81,0`);
  assert.equal(input.native.status, 37);
  const output: Buffer[] = [];
  const compiled = instantiate(module, (_, b) => {output.push(Buffer.from(b)); return b.length;});
  const resident = instantiate(module, (_, b) => b.length);
  for (const r of [compiled, resident]) {
    r.load(input.bytes);
    assert.equal(r.run(8192).code, 6);
    assert.equal(r.work().emittedInstructions, 512n);
  }
  assert(await compiled.compilePending());
  for (const grant of [0, 512 * 32, 3, 509, 5, 1, 506, 7, 505, 10, 502, 65536]) {
    const a = compiled.run(grant);
    const b = resident.run(grant);
    assert.deepEqual(a, b);
    assert.deepEqual(compiled.context(), resident.context());
    assert.equal(compiled.work().retired, resident.work().retired);
    assert.equal(compiled.work().units, resident.work().units);
    if (grant === 512 * 32) {
      assert.equal(compiled.work().compiledEntries, 1n);
      assert.equal(compiled.work().compiledRetired, BigInt(grant));
    }
    if (grant === 65536) assert.equal(a.exit, 37);
  }
  assert.equal(resident.work().compiledEntries, 0n);
  assert.deepEqual(Buffer.concat(output), input.native.stdout);
  compiled.discard();
  resident.discard();
});

test('a failing generated store charges only its attempt and leaves the exact prefix', async () => {
  const input = await assemble(`mov $4096,%ecx
lea data(%rip),%rdi
xor %esi,%esi
again:
cmp $1,%ecx
cmove %rsi,%rdi
bad: mov %ecx,(%rdi)
dec %ecx
jnz again
ud2
.data
data: .long 0`);
  assert.equal(input.native.signal, 'SIGSEGV');
  const compiled = instantiate(module, () => assert.fail());
  const resident = instantiate(module, () => assert.fail());
  for (const r of [compiled, resident]) {
    r.load(input.bytes);
    assert.equal(r.run(8192).code, 6);
  }
  assert(await compiled.compilePending());
  const stop = compiled.run(32768);
  assert.deepEqual(stop, resident.run(32768));
  assert.equal(stop.code, 2);
  assert.equal(stop.pc, input.symbols.get('bad'));
  assert.equal(stop.fault, 0n);
  assert.deepEqual(compiled.context(), resident.context());
  const w = compiled.work();
  assert.equal(w.retired, 3n + 4095n * 5n + 2n);
  assert.equal(w.units, w.retired + 1n);
  assert.equal(w.compiledEntries, 1n);
  assert.equal(resident.work().compiledEntries, 0n);
  compiled.discard();
  resident.discard();
});

test('wide products, bit scans, stack and memory updates agree at every cut', async () => {
  await checkedIntegerLoop([
    'push %rax', 'push %rsp', 'pop %rsp', 'pop %rbx',
    'mulq (%rdi)', 'adc %rdx,%rbx', 'imul %bl', 'mul %bx', 'imul %ebx',
    'add %rax,(%rdi)', 'subq $1,(%rdi)', 'adcq $0,(%rdi)',
    'bsrq (%rdi),%r10', 'bsfl %esi,%r11d', 'popcnt %rbx,%r9',
    'bt $52,%rbx', 'bt %r11d,%ebx', 'btc $5,%ebx', 'btr %r11,%rbx', 'bts $3,%bx',
    'mov $7,%r8d', 'mov $1026,%eax', 'div %r8b', 'xor %edx,%edx', 'div %r8w',
    'mov $-532,%eax', 'mov $-1,%edx', 'idiv %r8d', 'xor %edx,%edx', 'divq (%rdi)',
    'shld $1,%rbx,%rax', 'shrd $17,%edx,%ebx', 'shld $16,%ax,%bx', 'shrd $0,%bx,%ax',
    'xor %r9,%rbx', 'xor %r10,%rax', 'dec %ecx', 'jnz again',
  ]);
});

test('a funded block and all its cuts agree on live flags and the final store', async () => {
  await checkedIntegerLoop([
    'mov (%rdi),%r8', 'add %rax,%r8', 'inc %esi', 'adc $0,%rax',
    'imul %r8,%rax', 'imul %rax,%r8', 'seto %dl', 'cmovc %rax,%r8',
    'add %r8,%rax', 'shl %cl,%rax', 'sbb $1,%r8', 'not %r8',
    'imul %r8,%rax', 'shr $3,%rax', 'xor %rdx,%r8', 'mov %r8,(%rdi)',
    'dec %ecx', 'jnz again',
  ]);
});

test('a failed interior load exposes the same flags on short and full grants', async () => {
  const input = await assemble(`lea data(%rip),%rdi
mov $8000,%ecx
mov $-1,%rax
again:
add $1,%rax
inc %esi
bad: mov (%rdi),%rbx
xor %edx,%edx
cmp $6000,%ecx
cmove %rdx,%rdi
dec %ecx
jnz again
${report16}
.data
data: .quad 7`, false, false);
  const fault = input.symbols.get('bad');
  for (const n of [3, 8]) {
    const [compiled, scalar] = [0, 1].map(() => instantiate(module, () => assert.fail()));
    try {
      for (const r of [compiled, scalar]) {
        r.load(input.bytes);
        assert.equal(r.run(100000).code, 6);
        assert.equal(r.context().pc, input.symbols.get('again'));
      }
      assert(await compiled.compilePending());
      const warm = Number(compiled.register(1) - 5999n) * 8;
      assert(warm > 0);
      const reach = (cpu: typeof compiled, grant: number) => {
        const end = cpu.work().units + BigInt(grant);
        let stop = cpu.run(grant);
        while (stop.code === 6) stop = cpu.run(Number(end - cpu.work().units));
        return stop;
      };
      assert.deepEqual(reach(compiled, warm), reach(scalar, warm));
      assert.equal(compiled.register(7), 0n);
      const before = compiled.work();
      const stop = reach(compiled, n);
      assert.deepEqual(stop, reach(scalar, n));
      assert.equal(stop.code, 2);
      assert.equal(stop.pc, fault);
      assert.equal(stop.fault, 0n);
      assert.equal(compiled.work().retired - before.retired, 2n);
      assert.equal(compiled.work().units - before.units, 3n);
      assert.equal(compiled.work().compiledRetired - before.compiledRetired, 2n);
      assert.deepEqual(compiled.context(), scalar.context());
    } finally {
      compiled.discard();
      scalar.discard();
    }
  }
});

test('memory exchanges agree with Linux and scalar execution at every cut', async () => {
  await checkedIntegerLoop([
    'movabs $0xdeadbeef81234567,%rax', 'mov %eax,(%rdi)', 'mov $17,%ebx',
    'lock cmpxchg %ebx,(%rdi)', 'mov %rax,%r8', 'lock cmpxchg %ebx,(%rdi)',
    'xor %r8,%rbx', 'xchg %bh,(%rdi)', 'xchg %ax,2(%rdi)',
    'lock xadd %bl,(%rdi)', 'adc %rax,%rbx', 'lock xadd %bx,2(%rdi)',
    'xchg %ebx,(%rdi)', 'lock xadd %eax,(%rdi)', 'xchg %rax,(%rdi)',
    'lock xadd %rbx,(%rdi)', 'cmpxchg %ah,(%rdi)', 'cmpxchg %bx,(%rdi)',
    'lock cmpxchg %rbx,(%rdi)', 'mov (%rdi),%r8', 'xor %r8,%rax',
    'dec %ecx', 'jnz again',
  ]);
});

async function checkedIntegerLoop(body: string[]) {
  const input = await assemble(`lea data(%rip),%rdi
mov $-7,%rax
mov $-1,%r11
xor %esi,%esi
mov $3000,%ecx
again:
${body.join('\n')}
xor (%rdi),%rax
${report16}
.data
data: .quad 0xfedcba9876543211`);
  assert.equal(input.native.status, 37);
  const output: Buffer[] = [];
  const compiled = instantiate(module, (_, b) => {output.push(Buffer.from(b)); return b.length;});
  const resident = instantiate(module, (_, b) => b.length);
  for (const r of [compiled, resident]) {
    r.load(input.bytes);
    assert.equal(r.run(10000).code, 6);
    assert.equal(r.work().emittedInstructions, BigInt(body.length));
  }
  assert(await compiled.compilePending());
  const check = (n: number) => {
    const stop = compiled.run(n);
    const end = resident.work().units + BigInt(n);
    let other = resident.run(n);
    // The resident can also offer a long open prefix on a later visit.
    // Decline that optional preparation without giving it another grant.
    while (other.code === 6) other = resident.run(Number(end - resident.work().units));
    assert.deepEqual(stop, other);
    assert.deepEqual(compiled.context(), resident.context());
    assert.equal(compiled.work().retired, resident.work().retired);
    assert.equal(compiled.work().units, resident.work().units);
    return stop;
  };
  for (let n = 0; n <= body.length; n++) {
    const before = compiled.work();
    assert.equal(check(n).code, 0);
    assert.equal(compiled.work().compiledRetired - before.compiledRetired, BigInt(n));
    if (n < body.length) assert.equal(check(body.length - n).code, 0);
  }
  const before = compiled.work();
  assert.equal(check(19000).code, 0);
  assert.equal(compiled.work().compiledRetired - before.compiledRetired, 19000n);
  assert.equal(compiled.work().compiledEntries - before.compiledEntries, 1n);
  assert.equal(check(200000).exit, 37);
  assert.equal(resident.work().compiledRetired, 0n);
  assert.deepEqual(Buffer.concat(output), input.native.stdout);
  compiled.discard();
  resident.discard();
}

test('register copies and memory shifts stay in one region with exact prefix flags', async () => {
  await checkedIntegerLoop([
    'movq %rax,%xmm0', 'movq %r11,%xmm1', 'punpcklqdq %xmm1,%xmm0',
    'movdqa %xmm0,%xmm10', '.byte 0x66,0x45,0x0f,0x7f,0xd3', // MOVDQA store form, XMM10 to XMM11
    'pxor %xmm10,%xmm10', 'movdqu %xmm11,%xmm11', 'pmovmskb %xmm11,%edx',
    'xchg %al,%ah', 'xchg %esi,%edx', 'xchg %r8,%r11',
    'rorb %cl,(%rdi)', 'adc %rdx,%rax', 'sarw $1,1(%rdi)', 'shrq %cl,(%rdi)',
    'mov %rcx,(%rdi)', 'xor %rsi,%rax', 'dec %ecx', 'jnz again',
  ]);
});

for (const op of ['sarw $1,(%rdi)', 'adcq $1,(%rdi)', 'xchg %rdx,(%rdi)', 'lock cmpxchg %rdx,(%rdi)', 'lock xadd %rdx,(%rdi)']) {
  test('a denied update preserves the last completed flags for ' + op, async () => {
    const input = await assemble(`mov $4096,%ecx
lea data(%rip),%rdi
lea readonly(%rip),%rsi
again:
cmp $1,%ecx
cmove %rsi,%rdi
stc
bad: ${op}
dec %ecx
jnz again
ud2
.section .rodata
readonly: .quad 41
.data
data: .quad 11`);
    assert.equal(input.native.signal, 'SIGSEGV');
    const compiled = instantiate(module, () => assert.fail());
    const resident = instantiate(module, () => assert.fail());
    for (const r of [compiled, resident]) {
      r.load(input.bytes);
      assert.equal(r.run(8192).code, 6);
    }
    assert(await compiled.compilePending());
    const a = compiled.run(30000);
    assert.deepEqual(a, resident.run(30000));
    assert.deepEqual(compiled.context(), resident.context());
    assert.equal(a.code, 2);
    assert.equal(a.pc, input.symbols.get('bad'));
    assert.equal(a.fault, input.symbols.get('readonly'));
    assert.equal(a.flags & 0x41n, 0x41n);
    assert.equal(compiled.work().compiledEntries, 1n);
    assert.equal(compiled.work().retired, 3n + 4095n * 6n + 3n);
    assert.equal(compiled.work().units, compiled.work().retired + 1n);
    compiled.discard();
    resident.discard();
  });
}

test('a cut at a backward block reuses the same binding and its original RIP base', async () => {
  const input = await assemble(`mov $8192,%ecx
xor %eax,%eax
again:
call body
dec %ecx
jnz again
${report16}
common:
add amount(%rip),%eax
.rept 8
add %ecx,%eax
.endr
ret
body:
test $1,%ecx
jz common
inc %eax
jmp common
.section .rodata
amount: .long 17`);
  const compiled = instantiate(module, (_, b) => b.length);
  const scalar = instantiate(module, (_, b) => b.length);
  for (const r of [compiled, scalar]) {
    r.load(input.bytes);
    const stop = r.run(200000);
    assert.equal(stop.code, 6);
    assert.equal(stop.pc, input.symbols.get('body'));
  }
  assert(await compiled.compilePending());
  const entry = compiled.work();
  const prefix = (compiled.register(1) & 1n) === 0n ? 2 : 4;
  for (const grant of [prefix, 0, 1]) {
    const stop = compiled.run(grant);
    // The unbound side may offer the same interior as a new root.
    const end = scalar.work().retired + BigInt(grant);
    let reference = scalar.run(grant);
    for (let i = 0; i < grant && reference.code === 6; i++) {
      reference = scalar.run(Number(end - scalar.work().retired));
    }
    assert.deepEqual(stop, reference);
    assert.deepEqual(compiled.context(), scalar.context());
    if (grant !== 1) assert.equal(stop.pc, input.symbols.get('common'));
  }
  const after = compiled.work();
  assert.equal(after.compiledRetired - entry.compiledRetired, BigInt(prefix + 1));
  assert.equal(after.compiledEntries - entry.compiledEntries, 2n);
  assert.equal(after.regionBuilds, entry.regionBuilds);
});

test('observed branches and a final return stay together through a budget cut', async () => {
  const input = await assemble(`mov $8192,%ecx
xor %eax,%eax
again:
call body
resumed:
dec %ecx
jnz again
${report16}
body:
test $1,%ecx
jz both
inc %eax
both:
.rept 10
add %ecx,%eax
.endr
out:
ret`);
  assert.equal(input.native.status, 37);
  const bytes: Buffer[] = [];
  const compiled = instantiate(module, (_, b) => {bytes.push(Buffer.from(b)); return b.length;});
  const resident = instantiate(module, (_, b) => b.length);
  for (const cpu of [compiled, resident]) {
    cpu.load(input.bytes);
    const stop = cpu.run(200000);
    assert.equal(stop.code, 6);
    assert.equal(stop.pc, input.symbols.get('body'));
  }
  assert(await compiled.compilePending());
  const start = compiled.work();
  const count = 12 + Number(compiled.register(1) & 1n);
  for (const [n, name] of [[count, 'out'], [0, 'out'], [1, 'resumed']] as const) {
    const stop = compiled.run(n);
    assert.deepEqual(stop, resident.run(n));
    assert.equal(stop.pc, input.symbols.get(name));
    assert.deepEqual(compiled.context(), resident.context());
  }
  assert.equal(compiled.work().compiledRetired - start.compiledRetired, BigInt(count));
  const end = compiled.run(200000);
  assert.equal(end.exit, 37);
  assert.deepEqual(Buffer.concat(bytes), input.native.stdout);
  // A stable observed return joins the caller's loop. Only the first
  // cut at RET and the remaining loop need to enter generated code.
  assert.equal(compiled.work().compiledEntries - start.compiledEntries, 2n);
  assert(compiled.work().compiledRetired - start.compiledRetired > 65000n);
  compiled.discard();
  resident.discard();
});

for (const entry of ['loop', 'body']) {
  test('a rewritten stack target leaves at the actual return address from ' + entry, async () => {
    const input = await assemble(`mov $5000,%ecx
xor %ebx,%ebx
${entry === 'loop' ? 'jmp loop' : ''}
loop:
call body
back:
dec %ecx
jnz loop
ud2
finish:
${report16}
body:
lea back(%rip),%rax
lea finish(%rip),%rdx
cmp $1,%ecx
cmove %rdx,%rax
mov %rax,(%rsp)
.rept 9
add %ecx,%ebx
.endr
out:
ret`);
    assert.equal(input.native.status, 37);
    const out: Buffer[] = [];
    const a = instantiate(module, (_, b) => {out.push(Buffer.from(b)); return b.length;});
    const b = instantiate(module, (_, v) => v.length);
    for (const cpu of [a, b]) {
      cpu.load(input.bytes);
      const stop = cpu.run(200000);
      assert.equal(stop.code, 6);
      assert.equal(stop.pc, input.symbols.get(entry));
    }
    assert(await a.compilePending());
    const remaining = Number(a.register(1));
    // A fallthrough reaches CALL without an entry visit. The callee
    // earns dispatch first in that case, after CALL has already retired.
    // Either way the last return skips DEC and JNZ.
    const count = 18 * remaining - 2 - Number(entry === 'body');
    const stop = a.run(count);
    const end = b.work().units + BigInt(count);
    let slow = b.run(count);
    while (slow.code === 6) slow = b.run(Number(end - b.work().units));
    assert.deepEqual(stop, slow);
    assert.equal(stop.pc, input.symbols.get('finish'));
    assert.deepEqual(a.context(), b.context());
    assert.equal(a.work().compiledEntries, 1n);
    assert.equal(a.work().compiledRetired, BigInt(count));
    assert.equal(a.run(200).exit, 37);
    assert.deepEqual(Buffer.concat(out), input.native.stdout);
    for (const cpu of [a,b]) cpu.discard();
  });
}

test('a generated divide faults before either output or the flags change', async () => {
  for (const [value, destination, div] of [[0, 'esi', 'divq %rsi'], [1, 'edx', 'divq %rsi'],
                                           [-1, 'esi', 'idivl %esi']] as const) {
    const signed = div.startsWith('i');
    const input = await assemble(`mov $2048,%ecx
mov $${value},%r10d
again:
mov $0x80000000,%eax
${signed ? 'mov $-1,%edx' : 'xor %edx,%edx'}
mov $1,%esi
cmp $1,%ecx
cmove %r10d,%${destination}
stc
fail: ${div}
dec %ecx
jnz again
ud2`);
    assert.equal(input.native.signal, 'SIGFPE');
    const a = instantiate(module, () => assert.fail());
    const b = instantiate(module, () => assert.fail());
    for (const cpu of [a,b]) {
      cpu.load(input.bytes);
      assert.equal(cpu.run(10000).code, 6);
    }
    assert(await a.compilePending());
    const result = a.run(50000);
    assert.deepEqual(result, b.run(50000));
    assert.equal(result.pc, input.symbols.get('fail'));
    assert.equal(result.flags & 1n, 1n);
    assert.deepEqual(a.context(), b.context());
    assert.equal(a.work().units, a.work().retired + 1n);
    assert.equal(a.work().retired, b.work().retired);
    assert.equal(a.work().compiledEntries, 1n);
    assert.equal(a.work().retired, 2n + 2047n * 9n + 6n);
    for (const cpu of [a,b]) cpu.discard();
  }
});

test('a changed indirect target commits the real call or jump, including CALL through the old RSP', async () => {
  for (const transfer of ['call *(%rsp)', 'call *%rax', 'jmp *(%rsp)', 'jmp *%rax']) {
    const call = transfer.startsWith('call');
    const input = await assemble(`mov $6000,%ecx
xor %ebx,%ebx
push %rcx
jmp again
again:
lea body(%rip),%rax
lea done(%rip),%rdx
cmp $1,%ecx
cmove %rdx,%rax
mov %rax,(%rsp)
pushfq
pop %rbx
transfer: ${transfer}
back:
dec %ecx
jnz again
ud2
body:
inc %ebx
${call ? 'ret' : 'jmp back'}
done:
${call ? 'pop %rsi' : ''}
pop %rax
and $0x8d5,%ebx
${report16}`);
    assert.equal(input.native.status, 37);
    const out: Buffer[] = [];
    const a = instantiate(module, (_, b) => {out.push(Buffer.from(b)); return b.length;});
    const b = instantiate(module, (_, v) => v.length);
    for (const cpu of [a, b]) {
      cpu.load(input.bytes);
      const stop = cpu.run(200000);
      assert.equal(stop.code, 6);
      assert.equal(stop.pc, input.symbols.get('again'));
    }
    assert(await a.compilePending());
    const start = a.work();
    const laps = Number(a.register(1)) - 1;
    // Stop on both sides of the predicted transfer, then change the
    // target on the last lap. A preparation request spends zero units.
    for (const [grant, pc] of [[7,'transfer'], [0,'transfer'], [1,'body'],
                               [laps * 12 - 1,'transfer'], [1,'done']] as const) {
      const end = a.work().units + BigInt(grant);
      for (const cpu of [a,b]) {
        let stop = cpu.run(grant);
        while (stop.code === 6) {
          if (cpu === a) assert(await cpu.compilePending());
          stop = cpu.run(Number(end - cpu.work().units));
        }
        assert.equal(stop.code, 0);
        assert.equal(stop.pc, input.symbols.get(pc));
        assert.equal(cpu.work().units, end);
      }
      assert.deepEqual(a.context(), b.context());
      assert.equal(a.work().retired, b.work().retired);
    }
    assert(a.work().compiledRetired - start.compiledRetired > BigInt(laps * 11));
    assert.equal(a.run(200).exit, 37);
    assert.deepEqual(Buffer.concat(out), input.native.stdout);
    for (const cpu of [a,b]) cpu.discard();
  }
});

test('an inaccessible indirect operand faults before pushing the return address', async () => {
  const input = await assemble(`mov $6000,%ecx
xor %ebx,%ebx
lea body(%rip),%rax
push %rax
jmp again
again:
mov %rsp,%rdi
cmp $1,%ecx
cmove %rbx,%rdi
bad: call *(%rdi)
dec %ecx
jnz again
ud2
body: ret`);
  assert.equal(input.native.signal, 'SIGSEGV');
  const a = instantiate(module, () => assert.fail());
  const b = instantiate(module, () => assert.fail());
  for (const cpu of [a,b]) {
    cpu.load(input.bytes);
    const stop = cpu.run(100000);
    assert.equal(stop.code, 6);
    assert.equal(stop.pc, input.symbols.get('again'));
  }
  const sp = a.register(4);
  for (const cpu of [a,b]) {
    let stop: RunResult;
    do {
      if (cpu === a) assert(await cpu.compilePending());
      stop = cpu.run(100000);
    } while (stop.code === 6);
    assert.equal(stop.code, 2);
    assert.equal(stop.pc, input.symbols.get('bad'));
    assert.equal(stop.fault, 0n);
    assert.equal(cpu.register(4), sp);
    assert.equal(cpu.work().units, cpu.work().retired + 1n);
  }
  assert(a.work().compiledRetired > 0n);
  assert.deepEqual(a.context(), b.context());
  for (const cpu of [a,b]) cpu.discard();
});

for (const filler of [0, 65536]) {
  test(`an open target is shared after ${filler} fresh starts`, async () => {
    // With or without graph renewal, the second loop has only two starts before
    // its direct jump lands at the still-live target.
    const input = await assemble(`
mov $7,%eax
xor %ebx,%ebx
mov $8192,%ecx
lea first(%rip),%rdi
jmp target
target:
call inner
ud2
inner:
mov %rdi,(%rsp)
ret
first:
cmc
dec %ecx
jnz target

.rept ${filler}
nop
.endr
mov $8192,%ecx
lea second(%rip),%rdi
jmp prefix
prefix:
inc %ebx
jmp target
second:
cmc
dec %ecx
jnz prefix
done:
${report16}`);
    assert.equal(input.native.status, 37);
    const out: Buffer[] = [];
    const cpu = instantiate(module, (_, b) => {out.push(Buffer.from(b)); return b.length;});
    cpu.load(input.bytes);
    const entries = [];
    let first = 0n;
    for (;;) {
      const end = cpu.run(500000);
      if (end.code !== 6) {
        assert.equal(end.exit, 37);
        break;
      }
      entries.push(end.pc);
      if (entries.length === 1) first = cpu.work().emittedInstructions;
      else assert.equal(cpu.work().emittedInstructions - first, 2n);
      assert(await cpu.compilePending());
    }
    assert.deepEqual(Buffer.concat(out), input.native.stdout);
    assert.deepEqual(entries, ['target', 'prefix'].map(k => input.symbols.get(k)));
    assert.equal(cpu.work().handoffs, 1n);
    cpu.discard();
  });
}

test('a short open prefix pays for dispatch only when it carries enough checked work', async () => {
  // Both regions end at the same unsupported CMC. Two cheap comparisons
  // around two loads should not fragment a loop. The call, store and
  // rewritten return each require a checked access.
  const reads = `mov (%rsp),%edx
cmp %ecx,%ecx
jne next
mov (%rsp),%ebx
cmp %edx,%ebx
jne next`;
  const stack = `call target
ud2
target:
mov %rdi,(%rsp)
ret`;
  for (const body of [reads, stack]) {
    const input = await assemble(`mov $8192,%ecx
mov $7,%eax
xor %ebx,%ebx
lea next(%rip),%rdi
jmp again
again:
${body}
next:
cmc
dec %ecx
jnz again
xor %ebx,%ebx
${report16}`);
    assert.equal(input.native.status, 37);
    const out: Buffer[] = [];
    const cpu = instantiate(module, (_, b) => {out.push(Buffer.from(b)); return b.length;});
    cpu.load(input.bytes);
    let stop = cpu.run(200000);
    if (body === stack) {
      assert.equal(stop.code, 6);
      assert.equal(stop.pc, input.symbols.get('again'));
      assert(await cpu.compilePending());
      stop = cpu.run(200000);
      const {compiledRetired, compiledEntries} = cpu.work();
      assert(compiledEntries > 0n);
      assert.equal(compiledRetired, 3n * compiledEntries);
    } else {
      assert.equal(cpu.work().regionBuilds, 0n);
    }
    assert.equal(stop.exit, 37);
    assert.deepEqual(Buffer.concat(out), input.native.stdout);
    cpu.discard();
  }
});

test('generated integer lanes agree at every cut for masked CL counts and partial registers', async () => {
  const body = ['add %rcx,%r8'];
  // The sign bit moves in opposite directions for byte and wider lanes.
  // Exercise overflow, carry-in and the preserved high bytes at each cut.
  for (const [lane, shift] of [['%ah', 8], ['%ax', 16], ['%eax', 32], ['%rax', 64]] as const) {
    const sign = 1n << BigInt(shift - 1);
    body.push('movabs $' + (lane === '%ah' ? 0x80a5n : sign) + ',%rax',
      'neg ' + lane, 'stc', 'sbb $0,' + lane, 'stc', 'adc $0,' + lane);
  }
  for (const op of ['rol', 'ror', 'shl', 'shr', 'sar']) {
    for (const lane of ['%ah', '%ax', '%eax', '%rax']) {
      body.push('mov %r8,%rax', op + ' %cl,' + lane);
    }
  }
  body.push('mov %r8,%rdx', 'shld %cl,%r8,%rdx', 'shrd %cl,%rdx,%rax',
    'shrd %cl,%eax,%edx', 'shld %cl,%ecx,%eax', 'shrd $16,%dx,%ax');
  // The following full overwrite may cover the shift chain only if it
  // is actually funded. ADC and SETP observe two different status lanes.
  body.push('add %r8,%rax', 'inc %ah', 'mov %eax,%ebx', 'adc %ebx,%eax',
    'shl %cl,%ah', 'xor %ebx,%eax', 'setp %dl', 'sub %edx,%eax');
  body.push('bt %rcx,%rax', 'btc $15,%ax', 'bts %ecx,%eax', 'btr %rcx,%rax',
    'bsf %rax,%rdx', 'bsr %rax,%rbx', 'popcnt %rax,%r9', 'dec %ecx', 'jnz again');
  const input = await assemble(`movabs $0xfedcba9876543211,%r8
mov $8000,%ecx
again:
${body.join('\n')}
${report16}`);
  const compiled = instantiate(module, (_, b) => b.length);
  const scalar = instantiate(module, (_, b) => b.length);
  for (const cpu of [compiled, scalar]) {
    cpu.load(input.bytes);
    assert.equal(cpu.run(10000).code, 6);
    assert.equal(cpu.work().emittedInstructions, BigInt(body.length));
  }
  const wasm = await WebAssembly.compile(compiled.pendingModule());
  assert(!WebAssembly.Module.imports(wasm).some(x => x.name === 'effect'));
  assert(await compiled.compilePending());
  const advance = (n: number) => {
    const end = scalar.work().units + BigInt(n);
    for (const cpu of [compiled, scalar]) {
      let stop = cpu.run(n);
      while (stop.code === 6 && cpu.work().units < end) stop = cpu.run(Number(end - cpu.work().units));
      assert.equal(cpu.work().units, end);
    }
    assert.deepEqual(compiled.context(), scalar.context());
    assert.equal(compiled.work().retired, scalar.work().retired);
  };
  for (let n = 1; n <= body.length; n++) {
    for (let count = 0; count < 64; count++) {
      const before = compiled.work().compiledRetired;
      advance(n);
      assert.equal(compiled.work().compiledRetired - before, BigInt(n));
      if (n < body.length) advance(body.length - n);
    }
  }
  assert.equal(scalar.work().compiledRetired, 0n);
  compiled.discard();
  scalar.discard();
});

test('forward joins and two backward targets share exact cuts across guarded memory', async () => {
  const input = await assemble(`lea cell(%rip),%rdi
mov $2000,%ecx
xor %eax,%eax
outer:
mov $3,%edx
inner:
add (%rdi),%eax
test $1,%dl
jz even
add $7,%eax
jmp joined
even:
xor $11,%eax
joined:
mov %eax,(%rdi)
dec %edx
jnz inner
dec %ecx
jnz outer
mov (%rdi),%ebx
${report16}
.data
cell: .long 5`);
  assert.equal(input.native.status, 37);
  const output: Buffer[] = [];
  const compiled = instantiate(module, (_, data) => {
    output.push(Buffer.from(data));
    return data.length;
  });
  const scalar = instantiate(module, (_, data) => data.length);
  for (const cpu of [compiled, scalar]) cpu.load(input.bytes);
  async function advance(cpu: typeof compiled, grant: number, bind: boolean) {
    const end = cpu.work().units + BigInt(grant);
    for (;;) {
      const stop = cpu.run(Number(end - cpu.work().units));
      if (stop.code !== 6) return stop;
      if (bind) assert(await cpu.compilePending());
    }
  }
  for (const grant of [4096, 0, ...Array(64).fill(1), 31, 191, 0, 513, 200000]) {
    const a = await advance(compiled, grant, true);
    const b = await advance(scalar, grant, false);
    assert.deepEqual(a, b);
    assert.deepEqual(compiled.context(), scalar.context());
    assert.equal(compiled.work().units, scalar.work().units);
    assert.equal(compiled.work().retired, scalar.work().retired);
    if (grant === 200000) assert.equal(a.exit, 37);
  }
  assert(compiled.work().compiledRetired > 10000n);
  assert.equal(scalar.work().compiledRetired, 0n);
  assert.deepEqual(Buffer.concat(output), input.native.stdout);
  compiled.discard();
  scalar.discard();
});

test('branch flags survive short grants, mixed consumers and signed or unsigned comparisons', async () => {
  for (const [ordinal, cc] of ['b','ae','e','ne','be','a','l','ge','le','g'].entries()) {
    const width = ['b','w','l','q'][ordinal % 4];
    const dst = ['%ah','%ax','%eax','%rax'][ordinal % 4];
    const op = ordinal % 2 ? 'sub' : 'cmp';
    const immediate = ['le','g'].includes(cc) ? -1 : ['e','ne','l','ge'].includes(cc) ? 0 : 1;
    const fixture = await assemble(`
      mov $20000,%ecx
      mov $-1,%r8
      xor %ebx,%ebx
    again:
      xor $-1,%r8
      mov %r8,%rax
      ${op}${width} $${immediate},${dst}
      j${cc} replace
      adc $0,%ebx
      jmp tail
    replace:
      mov %rax,%r9
      add $3,%ebx
    tail:
      dec %ecx
      jnz again
      ${report16}`);
    const machines = [instantiate(module, (_, b) => b.length), instantiate(module, (_, b) => b.length)];
    const [compiled, scalar] = machines;
    try {
      for (const cpu of machines) {
        cpu.load(fixture.bytes);
        assert.equal(cpu.run(100000).code, 6);
      }
      assert(await compiled.compilePending());
      for (let i = 0; i < 53; i++) {
        const grant = (i * 11) % 19;
        assert.deepEqual(compiled.run(grant), scalar.run(grant), cc + ' grant ' + grant);
        assert.deepEqual(compiled.context(), scalar.context());
      }
      assert(compiled.work().compiledRetired > 0n);
      assert.equal(scalar.work().compiledRetired, 0n);
    } finally {
      for (const cpu of machines) cpu.discard();
    }
  }
});

// Two loads can share a translation even when an intervening store
// aliases one of them. Each load still sees the current bytes.
test('a stable address shares no stale values or arithmetic flags across cuts', async () => {
  await checkedIntegerLoop([
    'add $1,%rax', 'movzbl 1(%rdi),%ebx', 'lea 7(%rbx),%esi', 'movzbl (%rdi),%edx',
    'mov %rax,(%rdi)', 'mov (%rdi),%r8', 'xor %r8,%rsi', 'add %rdx,%rax',
    'mov %esi,4(%rdi)', 'mov 4(%rdi),%ebx', 'sub $1,%ecx', 'jnz again',
  ]);
});

test('a failed second byte retains the intervening LEA, previous flags and exact prefix', async () => {
  const input = await assemble(`lea bytes(%rip),%rdi
lea last(%rip),%r9
mov $8000,%ecx
mov $-1,%rax
again:
add $1,%rax
movzbl (%rdi),%ebx
lea 7(%rbx),%esi
bad: movzbl 1(%rdi),%edx
cmp $6000,%ecx
cmove %r9,%rdi
sub $1,%ecx
jnz again
${report16}
.data
.p2align 12
bytes: .byte 5,6
.skip 4093
last: .byte 99`, false, false);
  const [compiled, scalar] = [0, 1].map(() => instantiate(module, () => assert.fail()));
  try {
    for (const cpu of [compiled, scalar]) {
      cpu.load(input.bytes);
      assert.equal(cpu.run(100000).code, 6);
    }
    assert(await compiled.compilePending());
    function advance(cpu: typeof compiled, grant: number) {
      const end = cpu.work().units + BigInt(grant);
      let stop = cpu.run(grant);
      while (stop.code === 6) stop = cpu.run(Number(end - cpu.work().units));
      return stop;
    }
    const stop = advance(compiled, 100000);
    assert.deepEqual(stop, advance(scalar, 100000));
    assert.equal(stop.code, 2);
    assert.equal(stop.pc, input.symbols.get('bad'));
    assert.equal(stop.fault, input.symbols.get('last')! + 1n);
    assert.equal(compiled.register(6), 106n);
    assert.deepEqual(compiled.context(), scalar.context());
    assert.equal(compiled.work().retired, scalar.work().retired);
    assert(compiled.work().compiledRetired > 1000n);
  } finally {
    compiled.discard();
    scalar.discard();
  }
});

test('a grant that ends in a register loop reached by a link resumes at its real start', async () => {
  // The outer lap has a branch in its middle and a load, so its region has
  // several entries and follows links. The inner lap keeps registers only.
  const input = await assemble(`lea cell(%rip),%rdi
mov $400,%edx
xor %eax,%eax
outer:
add (%rdi),%eax
test $1,%dl
jz even
add $7,%eax
even:
xor $11,%eax
mov $40,%ecx
inner:
add %rcx,%r8
xor %r8,%r9
add $3,%r9
dec %ecx
jnz inner
dec %edx
jnz outer
${report16}
.data
cell: .long 5`);
  const compiled = instantiate(module, (_, b) => b.length);
  const scalar = instantiate(module, (_, b) => b.length);
  for (const cpu of [compiled, scalar]) cpu.load(input.bytes);
  for (let n = 1; n < 700; n++) {
    const end = scalar.work().units + BigInt(n);
    while (compiled.work().units < end) {
      if (compiled.run(Number(end - compiled.work().units)).code === 6) await compiled.compilePending();
    }
    while (scalar.work().units < end) scalar.run(Number(end - scalar.work().units));
    assert.deepEqual(compiled.context(), scalar.context());
    if (scalar.context().pc === input.symbols.get('done')) break;
    if (scalar.work().units > 80000n) break;
  }
  assert(compiled.work().compiledRetired > 40000n);
  compiled.discard();
  scalar.discard();
});
