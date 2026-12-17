import assert from 'node:assert/strict';
import {test} from 'node:test';
import type {RunResult} from '../../src/sdk/engine.ts';

import {assemble, instantiate, module, report16} from './support.ts';

const diamond = `lea datum(%rip),%rsi
mov $10000,%ecx
xor %eax,%eax
call header
mov $1024,%r12d
calls:
mov $2,%ecx
call middle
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
      [{module: 'engine', name: 'memory', kind: 'memory'}]);
  assert.equal(await r.compilePending(), true);
  const stop = r.run(100000);
  assert.equal(stop.code, 1);
  assert.equal(stop.exit, input.native.status);
  assert.equal(stop.flags & 1n, 1n);
  assert(r.work().tier1Entries > 0n);
  assert(r.work().tier1Retired > 10000n);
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
      assert(r.work().tier1Retired > 20000n);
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
    if (compile) assert(runner.work().tier1Retired > 10000n);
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
  assert.ok(compiled.work().tier1Retired>0n);
  assert.equal(resident.work().tier1Retired,0n);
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
  assert.equal(r.work().tier1Entries - before.tier1Entries, 1n);
});
