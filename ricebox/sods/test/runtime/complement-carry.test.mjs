import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {openMapped} from '../../userspace.mjs';
import {assemble, equivalent} from './support.mjs';
import {mappedSpace} from './mapped-support.mjs';

const engine = await openMapped(await readFile(process.env.SODS_WASM));

test('CMC toggles only carry at two exact scalar budget boundaries', async () => {
  for (const carry of ['clc', 'stc']) {
    const program = await assemble(`
      xor %ecx, %ecx
      std
      ${carry}
    first: cmc
    second: cmc
    after: cld
      mov $37, %edi
      mov $60, %eax
      syscall
    `);
    assert.equal(program.native.status, 37);
    const {space, entry, stack} = mappedSpace(program.bytes);
    let stop = engine(space, {entry, stack, budget: 1});
    for (let i = 1; i < 3; ++i) stop = stop.resume();
    const before = stop.context();
    assert.equal(before.pc, program.symbols.get('first'));
    assert.equal(before.rflags & 1n, BigInt(carry === 'stc'));
    const mid = stop.resume();
    assert.deepEqual(mid.context(), {
      ...before, pc: program.symbols.get('second'), rflags: before.rflags ^ 1n,
    });
    const end = mid.resume();
    assert.deepEqual(end.context(), {...before, pc: program.symbols.get('after')});
    end.discard();
  }
});

test('CMC preserves Linux conditional branches and visible flags', async () => {
  await equivalent(`
    xor %eax, %eax
    stc
    cmc
    jc bad
    jnz bad
    pushfq
    cmc
    jnc bad
    jnz bad
    pushfq
    mov $1, %eax
    mov $1, %edi
    mov %rsp, %rsi
    mov $16, %edx
    syscall
    mov $37, %edi
    mov $60, %eax
    syscall
  bad: ud2
  `, [1, 2, 8192]);
});

test('LOCK CMC refuses at the original PC without executing the successor', async () => {
  const program = await assemble('.byte 0xf0, 0xf5; nop', false, false);
  const {space, entry, stack, traffic} = mappedSpace(program.bytes);
  assert.throws(() => engine(space, {entry, stack, budget: 1}),
    new RegExp('mapped execution stopped \\(3\\) at 0x' + entry.toString(16)));
  assert.equal(traffic.fetch, 2);
});
