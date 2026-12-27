import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';
import {spawnSync} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {openDirect} from '../../src/sdk/index.ts';
import {assemble, module} from './support.ts';
import {captureDirect, wasmWord} from './startup-observation.ts';

const add = 'addsd %xmm1,%xmm0', nop = 'nopl 0(%rax)';
const latch = ['dec %ecx', 'jnz loop'];
const seed = ['movdqu seed(%rip),%xmm0', 'movsd delta(%rip),%xmm1'];
const flags = ['pushfq', 'pop %r12'];
const report = [
  'sub $32,%rsp', 'movdqu %xmm0,(%rsp)', 'mov %r12,16(%rsp)',
  'stmxcsr 24(%rsp)', 'mov %ecx,28(%rsp)',
  'mov $1,%eax', 'mov $1,%edi', 'mov %rsp,%rsi', 'mov $32,%edx', 'syscall',
  'mov $37,%edi', 'mov $60,%eax', 'syscall',
  // Exact binary fractions, so the discarded probe changes no MXCSR bit.
  '.section .rodata', 'seed: .double 0.125', '.quad 0x7711da002edfa731',
  'delta: .double 0.03125',
];

async function probe(t: TestContext) {
  const run = await openDirect(module);
  const observed = captureDirect(t);
  return async (bytes: Uint8Array<ArrayBuffer>, expected: Buffer, argv = ['guest']) => {
    const chunks: Buffer[] = [];
    assert.equal(await run(bytes, (fd, chunk) => {
      assert.equal(fd, 1);
      chunks.push(Buffer.from(chunk));
      return chunk.length;
    }, {argv, env: [], randomBytes: new Uint8Array(16)}), 37);
    assert.deepEqual(Buffer.concat(chunks), expected);
    const e = observed.owner();
    return {
      retired: wasmWord(e, 'sods_work', 0),
      compiled: wasmWord(e, 'sods_work', 9),
      builds: wasmWord(e, 'sods_work', 20),
      requests: wasmWord(e, 'sods_work', 25),
      buildNodes: wasmWord(e, 'sods_work', 15),
    };
  };
}

test('a short first visit does not delay preparation on the next proved return', async t => {
  const input = await assemble([
    ...seed, 'mov (%rsp),%edi', 'xor %eax,%eax', 'cmp $1,%edi', 'setne %al',
    'lea 1(%eax),%ecx', 'xor %r10d,%r10d',
    'loop:', add, nop, ...latch, ...flags, 'test %r10d,%r10d', 'jnz report',
    ...seed, 'mov $2048,%ecx', 'mov $1,%r10d', 'xor %eax,%eax', 'xor %edi,%edi', 'stc', 'jmp loop',
    'report:', ...report,
  ].join('\n'));
  assert.ifError(input.native.error);
  assert.equal(input.native.status, 37);
  const dir = mkdtempSync(join(tmpdir(), 'sods-revisit-'));
  try {
    const file = join(dir, 'fixture');
    writeFileSync(file, input.bytes, {mode: 0o700});
    const withProbe = spawnSync(file, ['probe'], {timeout: 3000});
    assert.ifError(withProbe.error);
    assert.equal(withProbe.status, 37);
    assert.deepEqual(withProbe.stdout, input.native.stdout);
  } finally {
    rmSync(dir, {recursive: true, force: true});
  }
  const run = await probe(t);
  const a = await run(input.bytes, input.native.stdout);
  const b = await run(input.bytes, input.native.stdout, ['guest', 'probe']);
  assert.equal(b.retired - a.retired, 4n);
  for (const row of [a, b]) {
    assert.equal(row.compiled, 2047n * 4n);
    assert.equal(row.builds, 1n);
    assert.equal(row.requests, 1n);
    assert.equal(row.buildNodes, 4n);
  }
});

test('short returning laps can pay for one preparation across invocations', async t => {
  // Move the same NOPs to either side of the closing branch. Only the
  // continuous streak differs (123 vs. 164), not the program's output
  // or total retirement. Both must have one proved, compiled countdown.
  const runs = await Promise.all([false, true].map(inside => assemble([
    'mov $160,%r10d', 'outer:', ...seed, 'stc', 'mov $43,%ecx',
    'loop:', add, ...(inside ? [nop] : []), ...latch, ...flags,
    ...(inside ? [] : Array<string>(43).fill(nop)), 'dec %r10d', 'jnz outer', ...report,
  ].join('\n'))));
  const run = await probe(t);
  for (const [i, input] of runs.entries()) {
    assert.ifError(input.native.error);
    assert.equal(input.native.status, 37);
    assert.deepEqual(input.native.stdout, runs[0].native.stdout);
    const row = await run(input.bytes, input.native.stdout);
    assert.equal(row.retired, 28814n);
    assert.equal(row.builds, 1n);
    assert.equal(row.requests, 1n);
    // The region is at least the countdown. It may hold the outer lap too.
    assert(row.compiled >= (i === 0 ? 16341n : 23228n));
  }
});

test('many independent one-use countdowns do not share generation credit', async t => {
  // The reached candidates together exceed the live placement capacity.
  // No individual candidate pays for a new module.
  const runs = 2304;
  const input = await assemble([
    ...seed, 'stc', '.rept ' + runs, 'mov $2,%ecx', '1:', add, nop, 'dec %ecx', 'jnz 1b',
    '.endr', ...flags, ...report,
  ].join('\n'));
  assert.ifError(input.native.error);
  assert.equal(input.native.status, 37);
  const run = await probe(t);
  const row = await run(input.bytes, input.native.stdout);
  assert.equal(row.retired, BigInt(runs * 9 + 18));
  assert.equal(row.requests, 0n);
  assert.equal(row.builds, 0n);
  assert.equal(row.compiled, 0n);
});
