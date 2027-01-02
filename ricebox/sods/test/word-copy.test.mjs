import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {createElfRunner} from '../src/index.mjs';
import {assemble, module} from './runtime/support.mjs';
import {bootDirect} from './runtime/branch-dag/direct-owner.mjs';

const runElf = await createElfRunner(await readFile(process.env.SODS_WASM));
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const silent = () => assert.fail('unexpected I/O');

// The unlinked owner can lower the ordinary MOV alone. It has no
// authorization to borrow the paired read/write span.
async function referenceRun(owner, grant) {
  const end = owner.work().units + BigInt(grant);
  for (;;) {
    const stop = owner.run(Number(end - owner.work().units));
    if (stop.code !== 6) return stop;
    assert.ok(await owner.compilePending());
  }
}

function copy(count, overlap, reverse, reg) {
  const update = ['add $8,%rsi', 'add $8,%rdi'];
  if (reverse) update.reverse();
  const target = overlap ? 'source+' + overlap : 'destination+3';
  return `lea source(%rip),%rsi
lea ${target}(%rip),%rdi
mov $${count},${reg}
stc
header:
mov (%rsi),%r10
mov %r10,(%rdi)
${update.join('; ')}
dec ${reg}; jnz header
done:
pushfq; pop %r8
sub $40,%rsp
mov %r10,(%rsp); mov %r8,8(%rsp)
mov %rsi,16(%rsp); mov %rdi,24(%rsp); mov %rcx,32(%rsp)
mov $1,%eax; mov $1,%edi; mov %rsp,%rsi; mov $40,%edx; syscall
mov $1,%eax; mov $1,%edi; lea ${target}(%rip),%rsi; mov $${count * 8},%edx; syscall
mov $60,%eax; mov $37,%edi; syscall
.section .data
.balign 4096
source:
.set i,1
.rept ${count + 2}
.quad 0x8123456700000000 + i
.set i,i+1
.endr
.section .bss
.balign 4096
destination: .skip ${count * 8 + 3}`;
}

test('counted Qword copies keep scratch, flags, overlapping bytes and every budget cut', async () => {
  for (const [overlap, reverse, reg] of [
    [0, false, '%ecx'], [1, true, '%rcx'], [8, false, '%rcx'], [11, true, '%ecx']
  ]) {
    const f = await assemble(copy(4099, overlap, reverse, reg));
    assert.equal(f.native.status, 37);
    const chunks = [];
    const write = (fd, bytes) => {
      chunks.push(Buffer.from(bytes));
      return bytes.length;
    };
    const owner = bootDirect(module, f.bytes, write);
    const reference = bootDirect(module, f.bytes, silent);
    owner.linkedEntries();
    assert.equal(owner.run(8192, true).code, 6);
    const start = owner.work();
    assert.equal((await referenceRun(reference, Number(start.retired))).code, 0);
    assert.equal(owner.context().pc, f.symbols.get('header'));
    assert.deepEqual(owner.context(), reference.context());
    assert.ok(await owner.compilePending());
    let remaining = Number(owner.context().gpr[1]) * 6;
    let entries = 0n;
    const cut = async grant => {
      const before = owner.work();
      assert.equal(owner.run(grant, true).code, 0);
      assert.equal((await referenceRun(reference, grant)).code, 0);
      assert.deepEqual(owner.context(), reference.context());
      const work = owner.work();
      assert.equal(work.retired, reference.work().retired);
      assert.equal(work.units, reference.work().units);
      assert.equal(work.compiledRetired - before.compiledRetired, BigInt(grant));
      assert.equal(work.compiledEntries - start.compiledEntries, ++entries);
      remaining -= grant;
    };
    for (let phase = 0; phase < 6; phase++) await cut(1);
    for (let phase = 0; phase < 6; phase++) await cut(6 * 257 + 1);
    await cut(remaining);
    assert.equal(owner.context().pc, f.symbols.get('done'));
    assert.equal((await referenceRun(owner, 64)).exit, 37);
    assert.deepEqual(Buffer.concat(chunks), f.native.stdout);
    owner.discard();
    reference.discard();
    chunks.length = 0;
    assert.equal(await runElf(f.bytes, write, options), 37);
    assert.deepEqual(Buffer.concat(chunks), f.native.stdout);
  }
});

test('failing STORE retains the completed load and retires only the preceding prefix', async () => {
  const f = await assemble(`lea source(%rip),%rsi
lea destination(%rip),%rdi
mov $2050,%ecx
header: mov (%rsi),%rax
store: mov %rax,(%rdi)
add $8,%rsi; add $8,%rdi; dec %ecx; jnz header
ud2
.section .data
source: .fill 2048,8,1
.quad 0x817263540507090a,0
.section .bss
.balign 4096
destination: .skip 16384`, false, false);
  const owner = bootDirect(module, f.bytes, silent);
  const reference = bootDirect(module, f.bytes, silent);
  owner.linkedEntries();
  assert.equal(owner.run(8192, true).code, 6);
  const start = owner.work();
  assert.ok(await owner.compilePending());
  const stop = owner.run(20000, true);
  assert.deepEqual(stop, await referenceRun(reference, 20000));
  assert.deepEqual(owner.context(), reference.context());
  assert.equal(stop.pc, f.symbols.get('store'));
  assert.equal(stop.fault, f.symbols.get('destination') + 16384n);
  assert.equal(owner.context().gpr[0], 0x817263540507090an);
  const work = owner.work();
  assert.equal(work.compiledRetired - start.compiledRetired, work.retired - start.retired);
  assert.equal(work.compiledEntries - start.compiledEntries, 1n);
  assert.equal(work.units, work.retired + 1n);
  owner.discard();
  reference.discard();
});

test('a copy forecast needs observed work, a sustained count and a valid prefix', async () => {
  const long = await assemble(copy(4099, 0, false, '%ecx'));
  const owner = bootDirect(module, long.bytes, silent);
  owner.linkedEntries();
  // The prologue and first five operations cannot authorize the backedge.
  assert.equal(owner.run(9, true).code, 0);
  assert.equal(owner.work().regionRequests, 0n);
  assert.equal(owner.run(1, true).code, 6);
  assert.equal(owner.context().pc, long.symbols.get('header'));
  assert.equal(owner.work().retired, 10n);
  owner.discard();

  // A large counter must not turn the imminent memory fault into a new
  // speculative compilation request. Only the first two words are writable.
  const short = copy(8, 0, false, '%ecx');
  const fault = short.replace('mov $8,%ecx', 'mov $65536,%ecx')
      .replace('lea destination+3', 'lea destination+4080');
  for (const code of [short, fault]) {
    const f = await assemble(code, false, false);
    const probe = bootDirect(module, f.bytes, silent);
    probe.linkedEntries();
    assert.equal(probe.run(10, true).code, 0);
    assert.equal(probe.work().regionRequests, 0n);
    if (code === fault) {
      assert.equal(probe.run(12, true).code, 2);
      assert.equal(probe.work().regionRequests, 0n);
    }
    probe.discard();
  }
});

test('the last untaken copy lap contributes no hot credit', async () => {
  // One observed lap + ceil(4096/6) taken returns + one final lap.
  const firstHot = 1 + Math.ceil(4096 / 6) + 1;
  for (const n of [firstHot - 1, firstHot]) {
    const f = await assemble(copy(n, 0, false, '%ecx'));
    const owner = bootDirect(module, f.bytes, silent);
    owner.linkedEntries();
    const stop = owner.run(4 + 6 * n, true);
    if (n === firstHot) {
      assert.equal(stop.code, 6);
      assert.equal(owner.work().retired, 10n);
    } else {
      assert.equal(stop.code, 0);
      assert.equal(owner.work().regionRequests, 0n);
      assert.equal(owner.context().pc, f.symbols.get('done'));
    }
    owner.discard();
  }
});
