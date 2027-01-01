import assert from 'node:assert/strict';
import {test} from 'node:test';
import {resumeMachine, startMachine} from '../../src/sdk/index.ts';
import {STOP} from '../../src/sdk/engine.ts';
import {carriedAlone, linkedModule, unpackLinked} from '../../src/sdk/linked.ts';
import {module} from './support.ts';
import {longMode, ramBytes} from './long-mode.ts';

type Machine = Awaited<ReturnType<typeof startMachine>>;

// Hot loops that call, read and write, so that linked regions exist.
const image = longMode(`
  mov $0x90000,%esp
  mov $40000,%ecx
  xor %eax,%eax
again:
  call step
  dec %ecx
  jnz again
  hlt
step:
  add %rcx,%rax
  mov %rax,0x80000(,%rcx,1)
  testb $1,%cl
  jz even
  xorq $0x55,0x80000(,%rcx,1)
even:
  add 0x80000(,%rcx,1),%rax
  ret
`);

async function advance(cpu: Machine, units: bigint) {
  while (cpu.work().units < units) {
    const stop = cpu.run(Math.min(4096, Number(units - cpu.work().units)));
    if (stop.code === STOP.compile) await cpu.compilePending();
    else if (stop.code === STOP.halt) return true;
    else assert.equal(stop.code, STOP.budget, `stop at 0x${stop.pc.toString(16)}`);
  }
  return false;
}
function observe(cpu: Machine) {
  const memory = Uint8Array.from({length: 4096}, (_, i) => cpu.physical8(BigInt(0x80000 + i)));
  const {units, retired} = cpu.work();
  return {context: cpu.context(), memory, units, retired};
}

test('a saved machine continues exactly where the original does, with its translated code', async () => {
  const original = await startMachine(module, {image, ramBytes});
  try {
    assert.equal(await advance(original, 120_000n), false);
    const saved = original.save();
    const before = observe(original);
    assert(original.resources().compilations > 0);
    const copy = await resumeMachine(module, saved);
    // The copy owns its state: the original runs on without it.
    assert.equal(await advance(original, 10_000_000n), true);
    try {
      assert.deepEqual(observe(copy), before);
      const entries = copy.work().compiledEntries;
      assert.equal(await advance(copy, 130_000n), false);
      assert(copy.work().compiledEntries > entries, 'saved code runs');
      assert.equal(copy.resources().compilations, 0);
      assert.equal(await advance(copy, 10_000_000n), true);
      assert.deepEqual(observe(copy), observe(original));
    } finally { copy.discard(); }
    // One saved state starts any number of machines.
    const again = await resumeMachine(module, {state: saved.state, code: new WebAssembly.Module(saved.code)});
    try { assert.deepEqual(observe(again), before); } finally { again.discard(); }
  } finally { original.discard(); }
});

test('a resumed machine learns more and is saved again', async () => {
  const original = await startMachine(module, {image, ramBytes});
  assert.equal(await advance(original, 60_000n), false);
  const first = original.save();
  original.discard();
  const second = await resumeMachine(module, first);
  // Saving at once gives the same code and a machine of the same size. Only
  // the allocator's lists of free memory may differ.
  let previous = first;
  for (let i = 0; i < 4; i++) {
    const copy = await resumeMachine(module, previous), again = copy.save();
    copy.discard();
    assert(Buffer.from(again.code).equals(first.code));
    assert(again.state.length <= first.state.length, `${again.state.length} bytes after ${first.state.length}`);
    previous = again;
  }
  assert.equal(await advance(second, 120_000n), false);
  const saved = second.save();
  const third = await resumeMachine(module, saved);
  try {
    assert.deepEqual(observe(third), observe(second));
    assert.equal(await advance(third, 10_000_000n), true);
    assert.equal(await advance(second, 10_000_000n), true);
    assert.deepEqual(observe(third), observe(second));
  } finally { second.discard(); third.discard(); }
  // A compiled module does not give its bytes back.
  const fixed = await resumeMachine(module, {state: first.state, code: new WebAssembly.Module(first.code)});
  try { assert.throws(() => fixed.save(), TypeError); } finally { fixed.discard(); }
});

test('a machine saved before any translation resumes', async () => {
  const original = await startMachine(module, {image, ramBytes});
  const saved = original.save();
  original.discard();
  const copy = await resumeMachine(module, saved);
  try { assert.equal(await advance(copy, 10_000_000n), true); } finally { copy.discard(); }
});

test('a saved machine is refused when damaged or from another compiler', async () => {
  const cpu = await startMachine(module, {image, ramBytes});
  const {state, code} = cpu.save();
  cpu.discard();
  await assert.rejects(resumeMachine(module, {state: state.slice(0, -4096), code}), RangeError);
  await assert.rejects(resumeMachine(module, {state: state.slice(1), code}), TypeError);
  const other = state.slice(), at = Buffer.from(other).indexOf('"build":"') + 9;
  other[at] = other[at] === 48 ? 49 : 48;
  await assert.rejects(resumeMachine(module, {state: other, code}), /another compiler/);
});

test('later batches keep earlier compiled slots and a snapshot includes both', async () => {
  // Two groups of distinct loops. The long loop after each group lets
  // the new bindings settle before the next group starts.
  const image = longMode(`
    mov $0x90000,%esp
    .rept 2
      .rept 40
        mov $5000,%ecx
      1:
        add %rcx,%rax
        mov %rax,0x80000
        dec %ecx
        jnz 1b
      .endr
      mov $1200000,%ecx
    1:
      add %rcx,%rax
      mov %rax,0x80008
      dec %ecx
      jnz 1b
    .endr
    hlt
  `);
  const cpu = await startMachine(module, {image, ramBytes});
  const writes = new Map<number, number>();
  const set = WebAssembly.Table.prototype.set;
  try {
    try {
      WebAssembly.Table.prototype.set = function(slot, value) {
        if (value == null) writes.delete(slot);
        else writes.set(slot, (writes.get(slot) ?? 0) + 1);
        set.call(this, slot, value);
      };
      assert.equal(await advance(cpu, 5_500_000n), false);
      const packed = () => [...writes.values()].filter(n => n === 2).length;
      const first = packed();
      assert(first >= 32);
      assert.equal(await advance(cpu, 11_100_000n), false);
      // One binding, then one placement in a batch, per live slot.
      assert.equal(Math.max(...writes.values()), 2);
      assert(packed() >= first + 32);
    } finally { WebAssembly.Table.prototype.set = set; }
    const copy = await resumeMachine(module, cpu.save());
    try {
      assert.equal(await advance(cpu, 13_000_000n), true);
      assert.equal(await advance(copy, 13_000_000n), true);
      assert.deepEqual(observe(copy), observe(cpu));
      assert.equal(copy.resources().compilations, 0);
    } finally { copy.discard(); }
  } finally { cpu.discard(); }
});

test('regions that link to nothing are saved whole beside those that do', async () => {
  const machine = await startMachine(module, {image, ramBytes});
  try {
    await advance(machine, 120_000n);
    const bodies = unpackLinked(machine.save().code);
    assert(bodies.length > 0);
    const alone = [Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0), Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0, 0, 1, 0)];
    for (const list of [bodies, []]) {
      const code = linkedModule(list, alone);
      assert.deepEqual(carriedAlone(new WebAssembly.Module(code)), alone);
      assert.deepEqual(unpackLinked(code), list);
    }
  } finally { machine.discard(); }
});
