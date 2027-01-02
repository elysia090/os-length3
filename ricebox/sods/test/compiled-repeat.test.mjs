import assert from 'node:assert/strict';
import test from 'node:test';
import {assemble, instantiate, module} from './runtime/support.ts';

function machine(bytes) {
  const output = [];
  const cpu = instantiate(module, (_, data) => {
    output.push(Buffer.from(data));
    return data.length;
  });
  cpu.load(bytes);
  return {cpu, output};
}

// A preparation stop can occur halfway through the grant. The unbound
// machine resumes the same instruction without installing the offer.
async function run(cpu, budget, bind) {
  const end = cpu.executionUnits() + BigInt(budget);
  for (let i = 0; i < 32; i++) {
    const stop = cpu.run(Number(end - cpu.executionUnits()));
    if (stop.code !== 6) return [stop, cpu.context(), cpu.executionUnits(), cpu.work().retired];
    if (bind) assert.equal(await cpu.compilePending(), true);
  }
  assert.fail('repeated preparation without progress');
}

function program(instruction, backward, body = 'mov $17,%ecx') {
  const offset = backward ? '+128' : '';
  return `
    mov $12000,%r8d
    mov $93,%eax
    ${backward ? 'std' : 'cld'}
  again:
    lea input${offset}(%rip),%rsi
    lea output${offset}(%rip),%rdi
    ${body}
  repeat_here:
    ${instruction}
    adc $0,%r10
    inc %r9d
    dec %r8d
    jnz again
    cld
    mov $1,%eax
    mov $1,%edi
    lea output(%rip),%rsi
    mov $136,%edx
    syscall
    mov $60,%eax
    mov $37,%edi
    syscall
    .data
    .balign 4096
    .zero 4024
  input: .fill 17,8,0xaa
    .balign 4096
    .zero 4032
  output: .fill 17,8,${instruction.includes('movs') ? '0x5a' : '0xaa'}`;
}

for (const [ins, back] of [
  ['rep stosq', false], ['rep movsq', true], ['rep lodsq', true],
  ['repe cmpsq', false], ['repne scasq', true], ['addr32 rep stosq', true],
]) {
  test(`a bound ${ins} loop preserves page cuts, the final suffix and every short grant`, async () => {
    const elf = await assemble(program(ins, back));
    assert.equal(elf.native.status, 37);
    const a = machine(elf.bytes), b = machine(elf.bytes);
    for (const n of [30000, ...Array.from({length: 188}, (_, i) => i % 47), 400000]) {
      const state = await run(a.cpu, n, true);
      assert.deepEqual(state, await run(b.cpu, n, false));
      if (n === 400000) assert.equal(state[0].exit, 37);
    }
    assert.deepEqual(Buffer.concat(a.output), elf.native.stdout);
    assert.deepEqual(a.output, b.output);
    const work = a.cpu.work();
    assert.ok(work.compiledRetired > 80000n);
    assert.ok(work.compiledEntries < 1000n);
    assert.equal(b.cpu.work().compiledRetired, 0n);
    assert.equal(a.cpu.executionUnits() - work.retired, 12000n * 16n);
  });
}

test('a fault after a bound scan restores pre-REP flags and preserves completed elements', async () => {
  const elf = await assemble(`
    mov $12000,%r8d
    mov $93,%eax
    lea last(%rip),%r11
  again:
    lea input(%rip),%rdi
    mov $17,%ecx
    cmp $1,%r8d
    cmove %r11,%rdi
  scan: repne scasq
    dec %r8d
    jnz again
    ud2
    .data
    .balign 4096
  input: .fill 504,8,0xaa
  last: .fill 8,8,0xaa`, false, false);
  const a = machine(elf.bytes), b = machine(elf.bytes);
  const state = await run(a.cpu, 400000, true);
  assert.deepEqual(state, await run(b.cpu, 400000, false));
  assert.equal(state[0].code, 2);
  assert.equal(state[0].pc, elf.symbols.get('scan'));
  assert.equal(a.cpu.register(1), 9n);
  assert.equal(a.cpu.register(7), elf.symbols.get('last') + 64n);
  assert.equal(a.cpu.context().rflags & 64n, 64n);
  assert.ok(a.cpu.work().compiledRetired > 60000n);
});

test('zero, single and variable counts do not consume the next operation’s credit', async () => {
  const elf = await assemble(program('rep stosq', false, 'mov %r8d,%ecx; and $15,%ecx'));
  const a = machine(elf.bytes), b = machine(elf.bytes);
  for (const n of [60000, 37, 1, 0, 8, 9, 10, 400000]) {
    assert.deepEqual(await run(a.cpu, n, true), await run(b.cpu, n, false));
  }
  assert.deepEqual(Buffer.concat(a.output), elf.native.stdout);
  assert.ok(a.cpu.work().compiledRetired > 60000n);
  assert.ok(a.cpu.work().compiledEntries < 1000n);
});
