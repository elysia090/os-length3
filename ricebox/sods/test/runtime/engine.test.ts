import assert from 'node:assert/strict';
import {test} from 'node:test';

import {assemble, instantiate, module} from './support.ts';

test(
    'resident raw module imports only byte transport; clock is an optional binding',
    () => assert.deepEqual(
        WebAssembly.Module.imports(module).sort((a, b) => a.name.localeCompare(b.name)), [
          {module: 'io', name: 'write', kind: 'function'}
        ]));

test('one resident module runs actual ELF stdout and exit matching native', async () => {
  const input = await assemble(`mov $1,%eax
mov $1,%edi
lea message(%rip),%rsi
mov $6,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
message: .ascii "hello\\n"`);
  const out: [fd: number, bytes: Buffer][] = [];
  const runner = instantiate(module, (fd, b) => {
    out.push([fd, Buffer.from(b)]);
    return b.length;
  });
  runner.load(input.bytes);
  const stop = runner.run(1000);
  assert.equal(stop.code, 1);
  assert.equal(stop.exit, input.native.status);
  assert.deepEqual(
      Buffer.concat(out.filter(([fd]) => fd === 1).map(([, b]) => b)), input.native.stdout);
  assert.equal(runner.work().promoted, 0n);
});

test('finite budget retains exact state and resumes without decode or fetch', async () => {
  const input = await assemble(`mov $20,%eax
loop: inc %eax
cmp $30,%eax
jne loop
mov %eax,%edi
mov $60,%eax
syscall`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  assert.equal(r.run(4).code, 0);
  assert.equal(r.register(0), 21n);
  const first = r.work();
  assert.equal(r.run(3).code, 0);
  const second = r.work();
  assert.equal(second.fetched, first.fetched);
  assert.equal(second.decoded, first.decoded);
  assert.equal(second.placementHits - first.placementHits, 3n);
  const stop = r.run(1000);
  assert.equal(stop.code, 1);
  assert.equal(stop.exit, input.native.status);
});

test('ordinary page fault leaves the attempted instruction unretired', async () => {
  const input = await assemble(
      `stc
mov $0,%eax
mov (%rax),%rbx
mov $60,%eax
syscall`,
      false, false);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  const at = r.run(2);
  const before = r.work();
  const fault = r.run(1);
  assert.equal(fault.code, 2);
  assert.equal(fault.pc, at.pc);
  assert.equal(fault.flags, at.flags);
  assert.equal(fault.fault, 0n);
  assert.equal(r.work().retired, before.retired);
  assert.equal(r.executionUnits(), before.units + 1n);
});

test('invalid budgets are refused and do not execute', () => {
  const r = instantiate(module, (_, b) => b.length);
  for (const value of [-1, 0.5, Infinity, 2 ** 32, 1n])
    assert.throws(() => Reflect.apply(r.run, r, [value]), RangeError);
});

test('exposed u64 register bit patterns remain unsigned', async () => {
  const input = await assemble(`mov $0x8877665544332211,%rax
mov $60,%eax
syscall`);
  const r = instantiate(module, (_, b) => b.length);
  r.load(input.bytes);
  assert.equal(r.run(1).code, 0);
  assert.equal(r.register(0), 0x8877665544332211n);
});

test('documented clean replay includes empty and separate output streams', async () => {
  for (const [stdout, stderr, status] of [
           ['', '', 0], ['', '', 37], ['normal', '', 37], ['', 'error', 37],
           ['normal', 'error', 37]] satisfies [string, string, number][]) {
    const input = await assemble(`mov $17,%ecx
again: dec %ecx
jnz again
mov $1,%eax
mov $1,%edi
lea out(%rip),%rsi
mov $${stdout.length},%edx
syscall
mov $1,%eax
mov $2,%edi
lea err(%rip),%rsi
mov $${stderr.length},%edx
syscall
mov $60,%eax
mov $${status},%edi
syscall
.section .rodata
out: .ascii "${stdout}"
err: .ascii "${stderr}"`);
    for (const budget of [1, 8192]) {
      const output: [Buffer[], Buffer[]] = [[], []];
      const r = instantiate(module, (fd, b) => {
        assert(fd === 1 || fd === 2);
        output[fd - 1].push(Buffer.from(b));
        return b.length;
      });
      r.load(input.bytes);
      let stop;
      do {
        stop = r.run(budget);
      } while (stop.code === 0);
      assert.equal(stop.exit, input.native.status);
      assert.deepEqual(Buffer.concat(output[0]), input.native.stdout);
      assert.deepEqual(Buffer.concat(output[1]), input.native.stderr);
    }
  }
});

test('out-of-profile operation and syscall stop explicitly before retirement', async () => {
  for (const instruction of ['ud2', 'mov $101,%eax\nsyscall']) {
    const input = await assemble(
        `before: ${instruction}
mov $60,%eax
mov $0,%edi
syscall`,
        false, false);
    const r = instantiate(module, () => {
      throw new Error('refusal must not write');
    });
    r.load(input.bytes);
    const stop = r.run(8192);
    assert.equal(stop.code, 3);
    assert.equal(stop.exit, null);
    assert.equal(r.work().retired, instruction === 'ud2' ? 0n : 1n);
    const unchanged = r.work();
    assert.equal(r.run(0).pc, stop.pc);
    assert.deepEqual(r.work(), unchanged);
  }
});
