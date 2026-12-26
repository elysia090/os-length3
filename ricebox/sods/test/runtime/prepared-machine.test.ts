import assert from 'node:assert/strict';
import {test} from 'node:test';
import {resumeMachine, startMachine} from '../../src/sdk/index.ts';
import {module} from './support.ts';
import {longMode, ramBytes} from './long-mode.ts';

// The request protocol of linux/vmio.h without Linux. The start-up work
// depends on the first argument byte; '!' ends without a look at stdin.
const image = longMode(`
  movq $0x4007,0x2010
  mov $0x80000083,%eax
  mov %rax,0x4000
  mov $0x80000000,%ebx
  mov $0x90000,%esp
  mov $1,%eax
  mov $0x502,%edx
  outb %al,%dx
  movzbl 116(%rbx),%esi
  mov %esi,%edi
  mov $60000,%ecx
startup:
  imul $31,%esi,%esi
  add %ecx,%esi
  mov %esi,0x90000(,%rcx,4)
  dec %ecx
  jnz startup
  cmp $0x21,%edi
  je answer
  cmpl $0,40(%rbx)
  je answer
  mov $1,%eax
  mov $0x502,%edx
  outb %al,%dx
answer:
  mov %esi,0x2000(%rbx)
  mov 32(%rbx),%eax
  mov %al,0x2004(%rbx)
  mov 0x1000(%rbx),%al
  mov %al,0x2005(%rbx)
  mov 3956(%rbx),%rax
  mov %rax,0x2006(%rbx)
  movl $14,48(%rbx)
  movl $0x300,20(%rbx)
  movl $1,16(%rbx)
  mov $1,%eax
  mov $0x501,%edx
  outb %al,%dx
  hlt
`);
const boot = async () => {
  const vm = await startMachine(module, {image, ramBytes, commandLine: '', memoryImage: {type: 'batch', bytes: new Uint8Array(4096)}});
  await vm.untilHalt(1_000n);
  return vm;
};
type Output = {exit: number; stdout: Uint8Array};
const fixed = ({exit, stdout}: Output) => [exit, ...stdout.subarray(0, 6)];
const seed = ({stdout}: Output) => Buffer.from(stdout.subarray(6)).toString('hex');
const bytes = (s: string) => new TextEncoder().encode(s);

test('a prepared command gives each input the result of a whole run, without its start-up', async () => {
  const vm = await boot();
  const inputs = ['', 'x', 'yy', 'x'].map(bytes);
  try {
    const whole = [];
    for (const input of inputs) whole.push(fixed(await vm.runBatch(['a'], input)));
    await vm.prepare(['a']);
    const saved = vm.save(), at = vm.work().units, seeds = new Set<string>();
    for (const cpu of [vm, await resumeMachine(module, saved)]) {
      for (const [i, input] of inputs.entries()) {
        const result = await cpu.runInput(input);
        assert.deepEqual(fixed(result), whole[i]);
        assert(cpu.work().units - at < 100n, 'start-up is not repeated');
        seeds.add(seed(result));
      }
      await assert.rejects(cpu.runBatch(['a']), /batch boundary/);
      await assert.rejects(cpu.prepare(['a']), /batch boundary/);
      await assert.rejects(cpu.runInput(new Uint8Array(4097)), RangeError);
      if (cpu !== vm) cpu.discard();
    }
    assert.equal(seeds.size, 2 * inputs.length, 'every run has its own entropy');
  } finally { vm.discard(); }
});

test('a machine stays usable when a command cannot be prepared', async () => {
  const vm = await boot();
  try {
    await assert.rejects(vm.runInput(), /batch boundary/);
    const whole = fixed(await vm.runBatch(['a'], bytes('x')));
    await assert.rejects(vm.prepare(['!']), /without reading/);
    await assert.rejects(vm.prepare(['a'], 1_000n), RangeError);
    assert.deepEqual(fixed(await vm.runBatch(['a'], bytes('x'))), whole);
    await vm.prepare(['a']);
    await assert.rejects(vm.runInput(bytes('x'), 2n), RangeError);
    assert.deepEqual(fixed(await vm.runInput(bytes('x'))), whole);
  } finally { vm.discard(); }
});
