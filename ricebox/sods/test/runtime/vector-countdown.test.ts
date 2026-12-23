import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/sdk/index.ts';
import {assemble, instantiate, module} from './support.ts';
import {bootDirect} from './branch-dag/direct-owner.ts';
import {captureDirect, wasmWord} from './startup-observation.ts';

const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const setup = [
  'movdqu seed(%rip),%xmm0', 'movsd delta(%rip),%xmm1',
  'movdqu pair(%rip),%xmm4', 'mov $8192,%ecx', 'stc',
];
const close = ['dec %ecx', 'jnz loop'];
const report = [
  'pushfq', 'pop %r12', 'sub $48,%rsp', 'movdqu %xmm0,(%rsp)',
  'movdqu %xmm4,16(%rsp)', 'mov %r12,32(%rsp)', 'stmxcsr 40(%rsp)',
  'mov %ecx,44(%rsp)', 'mov %rsp,%rsi', 'mov $48,%edx',
  'mov $1,%edi', 'mov $1,%eax', 'syscall', 'mov $37,%edi', 'mov $60,%eax', 'syscall',
];
function program(body: string[], data = ['seed: .double 0.1', '.quad 0x7711da002edfa731', 'delta: .double 0.01']) {
  return [...setup, 'loop:', ...body, ...close, ...report, '.section .rodata', ...data,
    'pair: .quad 0x1050200012223330, 0x93fac832101b36c8'].join('\n');
}

const add = 'addsd %xmm1,%xmm0', packed = 'paddd %xmm1,%xmm4';
const nop = 'nopl 0(%rax)'; // no memory access
const cases: [string, string[]][] = [
  ['leading NOP', [nop, add]],
  ['trailing NOP', [add, nop]],
  ['mixed', [nop, packed, nop, add, 'nop']],
  ['packed', [nop, packed, 'nop']],
  ['128 starts', Array<string>(126).fill(add)],
  ['129 starts', Array<string>(127).fill(add)],
  ['129 packed starts', Array<string>(127).fill(packed)],
];

for (const [name, body] of cases) {
  test('Direct keeps one observed vector countdown: ' + name, async t => {
    const {bytes, native} = await assemble(program(body));
    assert.ifError(native.error);
    assert.equal(native.status, 37);
    assert.equal(native.stdout.length, 48);
    const width = body.length + close.length;
    const remaining = (8192 - 1) * width;
    const launch = await openDirect(module);
    const observed = captureDirect(t);
    const chunks: Buffer[] = [];
    assert.equal(await launch(bytes, (fd, data) => {
      assert.equal(fd, 1);
      chunks.push(Buffer.from(data));
      return data.length;
    }, options), native.status);
    assert.deepEqual(Buffer.concat(chunks), native.stdout);
    const owner = observed.owner();
    assert.equal(wasmWord(owner, 'sods_work', 9), BigInt(remaining));
    assert.equal(wasmWord(owner, 'sods_work', 20), 1n);
    assert.equal(wasmWord(owner, 'sods_work', 24), BigInt(width));

    // The first taken lap supplies the actual edge. Then resume at every
    // instruction (including each NOP, DEC and JNZ), before a full grant.
    const output: Buffer[] = [];
    const direct = bootDirect(module, bytes, (fd, data) => {
      assert.equal(fd, 1);
      output.push(Buffer.from(data));
      return data.length;
    });
    direct.enableEntry();
    direct.linkedEntries();
    const reference = instantiate(module, () => assert.fail());
    reference.load(bytes);
    const first = setup.length + width;
    assert.equal(direct.run(first, true).code, 6);
    assert.equal(direct.executionUnits(), BigInt(first));
    assert(await direct.compilePending());
    assert.equal(reference.run(first).code, 0);
    assert.deepEqual(direct.context(), reference.context());
    for (let i = 0; i < width; i++) {
      assert.deepEqual(direct.run(1, true), reference.run(1));
      assert.deepEqual(direct.context(), reference.context());
    }
    assert.equal(direct.run(remaining - width, true).code, 0);
    assert.equal(direct.work().compiledRetired, BigInt(remaining));
    assert.equal(direct.work().compiledEntries, BigInt(width + 1));
    assert.equal(direct.context().gpr[1], 0n);
    assert.equal(direct.run(report.length, true).code, 0);
    assert.deepEqual(Buffer.concat(output), native.stdout);
    assert.equal(direct.run(report.length, true).exit, native.status);
  });
}

test('a refused FP step retires preceding padding but not the refused operation', async () => {
  const {bytes, symbols} = await assemble(program(['nop', 'multiply: mulsd %xmm1,%xmm0'], [
    'seed: .quad 0x0020000000000000, 0x7711da002edfa731', 'delta: .double 0.5',
  ]), false, false);
  const direct = bootDirect(module, bytes, () => assert.fail());
  direct.enableEntry();
  direct.linkedEntries();
  const reference = instantiate(module, () => assert.fail());
  reference.load(bytes);
  const opening = setup.length + 4;
  assert.equal(direct.run(opening, true).code, 6);
  assert(await direct.compilePending());
  assert.equal(reference.run(opening).code, 0);
  const stop = direct.run(32, true);
  assert.equal(stop.code, 3);
  assert.equal(stop.pc, symbols.get('multiply'));
  assert.deepEqual(stop, reference.run(32));
  assert.deepEqual(direct.context(), reference.context());
  assert.equal(direct.work().compiledRetired, 1n);
  assert.equal(direct.work().retired, BigInt(opening + 1));
});
