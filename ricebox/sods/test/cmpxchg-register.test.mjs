import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openMapped} from '../userspace.mjs';
import {assemble, equivalent, instantiate, module} from './runtime/support.mjs';
import {mappedSpace} from './runtime/mapped-support.mjs';

const exit = 'mov $37,%edi; mov $60,%eax; syscall';

test('CMPXCHG writes a register only on a match, including aliases and high bytes', async () => {
  const rows = [];
  for (const [suffix, acc, src, dst] of [
    ['l', 'eax', 'ebx', 'edx'], ['q', 'rax', 'rbx', 'rdx'],
    ['w', 'ax', 'bx', 'dx'], ['b', 'al', 'bl', 'dl'],
    ['b', 'al', 'bh', 'dh'], ['b', 'al', 'bl', 'ah'],
    ['l', 'eax', 'r9d', 'r12d'],
  ]) {
    for (const [from, to] of [[src, dst], [acc, dst], [src, acc], [dst, dst]]) {
      for (const equal of [false, true]) {
        // Compare all affected registers, including upper bits, and only
        // arithmetic flags. Load the aliased byte last for AH against AL.
        rows.push(`
          movabs $0x1122334411111111,%rax
          movabs $0x67010203bacd1234,%rbx
          movabs $0xabcde123${equal ? '11111111' : '33333333'},%rdx
          mov %rbx,%r9
          mov %rdx,%r12
          ${suffix === 'q' && equal ? 'mov %rax,%rdx' : ''}
          ${dst === 'ah' && !equal ? 'mov $33,%ah' : ''}
          cmpxchg${suffix} %${from},%${to}
          pushfq; pop %r15; and $0x8d5,%r15
          push %r15; push %rax; push %rbx; push %rdx; push %r9; push %r12`);
      }
    }
  }
  await equivalent(`${rows.join('\n')}
    mov %rsp,%rsi; mov $${rows.length * 48},%edx
    mov $1,%edi; mov $1,%eax; syscall
    ${exit}`, [1, 7, 8192]);
});

test('failed memory CMPXCHG still needs a write and rolls back on denial', async () => {
  for (const section of ['.data', '.section .rodata']) {
    const f = await assemble(`
      mov $17,%eax; mov $73,%ebx; cmp %eax,%eax
    site: lock cmpxchgl %ebx,cell(%rip)
    after: ${exit}
      ${section}
    cell: .long 33`);
    const writable = section === '.data', cell = f.symbols.get('cell');
    assert.equal(f.native.signal ?? f.native.status, writable ? 37 : 'SIGSEGV');
    const r = instantiate(module, () => assert.fail('unexpected output'));
    r.load(f.bytes);
    const before = r.run(3);
    assert.equal(before.pc, f.symbols.get('site'));
    const after = r.run(1);
    assert.equal(after.code, writable ? 0 : 2);
    assert.equal(after.pc, writable ? f.symbols.get('after') : before.pc);
    assert.equal(r.register(0), writable ? 33n : 17n);
    assert.equal(r.register(3), 73n);
    if (!writable) {
      assert.equal(after.fault, cell);
      assert.equal(after.flags, before.flags);
    }
    const {space, entry, stack, traffic} = mappedSpace(f.bytes);
    const mapped = await openMapped(module);
    const run = () => mapped(space, {entry, stack, budget: 4});
    if (writable) {
      const stop = run();
      assert.equal(stop.context().gpr[0], 33n);
      stop.discard();
      assert.deepEqual(traffic.write.map(([p, n]) => [p, Number(n)]), [[cell, 4]]);
    } else {
      assert.throws(run, /mapped execution stopped \(2\)/);
      assert.deepEqual(traffic.write, []);
    }
    assert.equal(new DataView(space.memory.buffer).getUint32(Number(cell), true), 33);
  }
});
