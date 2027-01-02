// Compiled code keeps the pages it has checked. Every change of a mapping,
// and code placed in a page it stores to, must end that at once.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {assemble} from './support.ts';
import {openDirect} from '../../src/sdk/index.ts';

const wasm = await readFile(process.env.SODS_WASM ?? new URL('../../compiler.wasm', import.meta.url));
const run = await openDirect(wasm);
const registers = ['rdi', 'rsi', 'rdx', 'r10', 'r8', 'r9'];
const call = (n: number, ...args: (string | number)[]) => [
  ...args.map((a, i) => `mov ${typeof a === 'number' ? '$' + a : a},%${registers[i]}`),
  `mov $${n},%eax`, 'syscall'];
// Not one of the loops that run as a transfer: XOR into memory, then fold it.
const lap = ['mov %r12,%rdi', 'mov $8192,%ecx',
  'w: xorb %bl,(%rdi)', 'inc %rdi', 'dec %ecx', 'jnz w',
  'mov %r12,%rsi', 'mov $8192,%ecx',
  'r: movzbl (%rsi),%eax', 'rol $5,%rbp', 'xor %rax,%rbp', 'inc %rsi', 'dec %ecx', 'jnz r'];
const end = ['mov %rbp,out(%rip)', ...call(1, 1, '$out', 8), ...call(60, 0)];
const data = ['.bss', '.balign 8', 'out: .skip 8'];
const program = (setup: string[], between: string[]) => [
  ...setup, 'xor %ebp,%ebp', 'mov $200,%r15d',
  'O: lea 7(%r15),%ebx', ...lap, ...between, 'dec %r15d', 'jnz O', ...end, ...data].join('\n');
const map = (fixed: boolean) =>
  call(9, fixed ? '%r12' : 0, 8192, 3, fixed ? 0x32 : 0x22, -1, 0);

const cases: Record<string, string> = {
  'a new mapping at the same address reads as zero':
    program([...map(false), 'mov %rax,%r12'], map(true)),
  'an unmapped page and its successor':
    program([...map(false), 'mov %rax,%r12'],
      [...call(11, '%r12', 8192), ...map(true), 'add %rax,%rbp', 'sub %r12,%rbp']),
  'a program break that shrinks and grows':
    program([...call(12, 0), 'mov %rax,%r12', 'lea 8192(%r12),%r13', ...call(12, '%r13')],
      [...call(12, '%r12'), ...call(12, '%r13')]),
  'rights removed and restored':
    program([...map(false), 'mov %rax,%r12'],
      [...call(10, '%r12', 4096, 1), 'xor (%r12),%rbp', ...call(10, '%r12', 4096, 3)]),
  // One loop stores to the page before the code, then changes the operand
  // of a MOV. The code first runs when that loop has long been compiled.
  'code written by a compiled loop': [
    'lea page(%rip),%r12', ...call(10, '%r12', 8192, 7), 'xor %ebp,%ebp', 'mov $200,%r15d',
    'O: lea change(%rip),%rsi', 'mov %r15b,2049(%rsi)', 'lea 2048(%r12),%rdi', 'mov $2056,%ecx',
    'c: movzbl (%rsi),%eax', 'xor %al,(%rdi)', 'inc %rsi', 'inc %rdi', 'dec %ecx', 'jnz c',
    'cmp $100,%r15d', 'ja s', 'call code', 'rol $3,%rbp', 'xor %rax,%rbp',
    's: dec %r15d', 'jnz O', ...end,
    '.balign 4096', 'page: .skip 4096', 'code: mov $1,%eax', 'add $3,%rax', 'ret', '.balign 4096',
    '.bss', '.balign 4096', 'change: .skip 4096', ...data.slice(1)].join('\n'),
};

for (const [name, source] of Object.entries(cases)) test(name, async () => {
  const {bytes, native} = await assemble(source);
  const chunks: Buffer[] = [];
  const status = await run(bytes, (_fd: number, d: Uint8Array) => (chunks.push(Buffer.from(d)), d.length),
    {randomBytes: new Uint8Array(16)});
  assert.equal(native.status, 0);
  assert.equal(status, 0);
  assert.equal(native.stdout.length, 8);
  assert.deepEqual(Buffer.concat(chunks), Buffer.from(native.stdout));
});

test('a page made read-only stops the loop that stored to it', async () => {
  const source = program([...map(false), 'mov %rax,%r12'],
    ['cmp $100,%r15d', 'jne s', 'lea 4096(%r12),%r13', ...call(10, '%r13', 4096, 1), 's:']);
  const {bytes, native} = await assemble(source);
  assert.equal(native.signal, 'SIGSEGV');
  await assert.rejects(run(bytes, () => assert.fail('no output'), {randomBytes: new Uint8Array(16)}), /stopped/);
});
