import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../../src/sdk/index.ts';
import {bootDirect} from '../branch-dag/direct-owner.ts';
import {assemble, module} from '../support.ts';
import {instructions} from './shape.ts';

const names = ['rax', 'rcx', 'rdx', 'rbx', 'r8'] as const;
const flagMask = 0x8d5n;
const warm = 16384;
const k = 131072;
const start = ['mov $0,%rax', 'mov $0,%rdx', 'mov $0,%rbx', 'mov $0,%r8'];
const report = [
  ...[...names].reverse().map(r => 'push %' + r),
  `mov $${8 * (names.length + 1)},%edx`,
  'mov %rsp,%rsi', 'mov $1,%edi', 'mov $1,%eax', 'syscall',
  'mov $37,%edi', 'mov $60,%eax', 'syscall',
];

function binomial(n: bigint, j: number) {
  let c = 1n;
  for (let i = 1n; i <= j; i++) c = c * (n + 1n - i) / i;
  return BigInt.asUintN(64, c);
}

// Intercept the native backedge after the requested number of complete
// laps using a separate countdown. Preserve the real flags across that
// instrumentation, then execute the precise suffix before the output.
function nativeCut(init: string[], payload: string[], count: bigint, laps: number, phase: number) {
  return assemble([
    ...init, `mov $${count},%rcx`, `mov $${laps},%r11d`,
    'head:', ...payload, 'pushfq', 'dec %r11d', 'jz cut',
    'popfq', 'jnz head', 'ud2', 'cut:', 'popfq', ...payload.slice(0, phase),
    'pushfq', ...report,
  ].join('\n'));
}

function cutoff(bytes: Uint8Array) {
  const {operations} = instructions(bytes);
  const choices = operations.filter(o => o.op === 0x56); // i64.gt_u
  assert.equal(choices.length, 1, 'one Newton prefix choice, not matrix powers');
  const branch = operations.indexOf(choices[0]);
  assert.equal(operations[branch - 1].op, 0x42); // i64.const
  let at = operations[branch - 1].offset + 1, value = 0, scale = 1;
  for (;;) {
    const b = bytes[at++];
    value += (b & 127) * scale;
    scale *= 128;
    if (b < 128) {
      assert.equal(b & 64, 0, 'positive cutoff');
      break;
    }
  }
  assert.equal(operations[branch + 1].op, 0x04);
  const straight = operations.slice(branch + 2, operations.findIndex((o,i) => i > branch && o.op === 0x05));
  assert.ok(straight.length && straight.some(o => o.op === 0x84), 'paired odd factors');
  assert.ok(!straight.some(o => [0x03, 0x0c, 0x0d, 0x10, 0x11].includes(o.op)),
    'the selected long prefix cannot loop or call an interpreter');
  return value;
}

async function check(kind: 'quartic' | 'counter32' | 'cyclic') {
  const dependent = kind === 'counter32';
  const init = dependent
    ? [...start.slice(0, -1), 'mov $0x7ffffffffffe0000,%r8'] : start;
  const payload = ['add %rbx,%rax', 'add %rdx,%rbx', 'add %r8,%rdx',
    dependent ? 'add %rcx,%r8' : kind === 'cyclic' ? 'add %rax,%r8' : 'add $1,%r8',
    `dec %${dependent ? 'ecx' : 'rcx'}`];
  const length = payload.length + 1;
  const complete = k + (dependent ? 2 : 1); // DEC32 peels the first lap, always execute the last.
  const count = BigInt(complete + 1) | (dependent ? 0x8000000100000000n : 0n);
  const fixture = await assemble([
    'mov $2,%r11', `mov $${warm},%ecx`, 'reset:', ...init,
    ...[...payload, 'jnz L0'].map((op, i) => `L${i}: ${op}`),
    'done:', 'pushfq', 'dec %r11', 'jz report', 'pop %r10', `mov $${count},%rcx`, 'jmp reset',
    'report:', ...report,
  ].join('\n'));
  assert.equal(fixture.native.status, 37);
  const run = await openDirect(module);
  const output: Buffer[] = [];
  assert.equal(await run(fixture.bytes, (fd, bytes) => {
    assert.equal(fd, 1);
    output.push(Buffer.from(bytes));
    return bytes.length;
  }, {randomBytes: new Uint8Array(16)}), 37);
  assert.deepEqual(Buffer.concat(output), fixture.native.stdout);
  const goal = 2 + 2 * init.length + warm * length + 6;
  const cutoffPC = fixture.symbols.get('L0');
  const compare = (owner: ReturnType<typeof bootDirect>, expected: Buffer, pc: bigint | undefined) => {
    assert.equal(expected.length, 8 * (names.length + 1));
    const state = owner.context();
    assert.equal(state.pc, pc);
    const ids = [0, 1, 2, 3, 8];
    for (const [i, id] of ids.entries()) assert.equal(state.gpr[id], expected.readBigUInt64LE(8 * i), names[i]);
    assert.equal(state.rflags & flagMask, expected.readBigUInt64LE(8 * ids.length) & flagMask);
  };
  // Linked-only owners still exercise the Wasm emitter. Entry-enabled
  // owners must cover the same cuts without compiling the backedge.
  for (const checked of [false, true]) for (let phase = 0; phase < length; phase++) {
    const native = await nativeCut(init, payload, count, complete, phase);
    assert.equal(native.native.status, 37);
    const copied: Buffer[] = [];
    const owner = bootDirect(module, fixture.bytes, (fd, data) => {
      assert.equal(fd, 1);
      copied.push(Buffer.from(data));
      return data.length;
    });
    if (checked) owner.enableEntry();
    owner.linkedEntries();
    let hot: Uint8Array | undefined;
    for (let i = 0; owner.executionUnits() < BigInt(goal); i++) {
      assert.ok(i < 32, 'warm-up did not converge');
      const stop = owner.run(goal - Number(owner.executionUnits()));
      if (stop.code === 6) {
        if (stop.pc === cutoffPC) hot = owner.pendingModule();
        assert.ok(await owner.compilePending());
      } else assert.equal(stop.code, 0);
    }
    assert.equal(owner.context().pc, cutoffPC);
    assert.equal(owner.context().gpr[1], count);
    if (checked) {
      assert.equal(hot, undefined);
    } else {
      assert.ok(hot, 'the countdown was compiled');
      if (kind === 'cyclic') {
        const {operations} = instructions(hot);
        assert.ok(!operations.some(o => o.op === 0x56), 'cyclic D has no sparse certificate');
        assert.ok(operations.some(o => o.op === 0x4b), 'the exact matrix powers remain available');
      } else {
        assert.ok(complete > cutoff(hot), 'the requested laps take the emitted closed prefix');
      }
    }
    const entry = owner.entryWork().retired;
    const before = owner.work();
    assert.equal(owner.run(complete * length + phase).code, 0);
    compare(owner, native.native.stdout, fixture.symbols.get('L' + phase));
    if (kind === 'quartic' && phase === 0) assert.equal(owner.register(0), binomial(BigInt(complete), 4));
    assert.equal(owner.run(length - phase).code, 0);
    compare(owner, fixture.native.stdout, fixture.symbols.get('done'));
    const after = owner.work();
    const paid = BigInt((complete + 1) * length);
    assert.equal(after.compiledRetired - before.compiledRetired, checked ? 0n : paid);
    assert.equal(owner.entryWork().retired - entry, checked ? paid : 0n);
    for (const key of ['retired', 'units'] as const) {
      assert.equal(after[key] - before[key], BigInt((complete + 1) * length), key);
    }
    for (const key of ['regionBuilds', 'regionBindings'] as const) {
      assert.equal(after[key] - before[key], 0n, key);
    }
    for (let i = 0; ; i++) {
      assert.ok(i < 20, 'execution did not exit');
      const stop = owner.run(1024);
      if (stop.code === 1) { assert.equal(stop.exit, 37); break; }
      if (stop.code === 6) assert.ok(await owner.compilePending());
      else assert.equal(stop.code, 0);
    }
    assert.deepEqual(Buffer.concat(copied), fixture.native.stdout);
  }
}

test('the quartic term keeps the high bits lost by dividing a wrapping product', async () => {
  assert.equal(binomial(BigInt(k), 4), 0xaaa8aaac7fff8000n);
  assert.equal(binomial(40000000n, 4), 0x3a47d7f938e7e980n);
  await check('quartic');
});

test('a fifth-difference chain reading DEC32 preserves the original high half and all cuts', async () => {
  await check('counter32');
});

test('a cyclic transform declines Newton and keeps exact stops in matrix powers', async () => {
  await check('cyclic');
});
