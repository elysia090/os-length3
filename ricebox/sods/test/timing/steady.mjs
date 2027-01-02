// Measure finite grants on one counted loop after preparing its region.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {bootDirect} from '../runtime/branch-dag/direct-owner.mjs';

const [compiler, width, mode, count] = process.argv.slice(2);
const trials = Number(count);
assert.ok(compiler && ['32', '64'].includes(width) && ['whole', 'capped'].includes(mode)
  && Number.isSafeInteger(trials) && trials > 0,
'node test/timing/steady.mjs COMPILER_WASM 32|64 whole|capped TRIAL_COUNT');
assert.equal(process.platform + '/' + process.arch, 'linux/x64');
process.env.SODS_WASM = resolve(compiler);
const {assemble, module} = await import('../runtime/support.mjs');
const {bytes, native, symbols} = await assemble(`
    mov $1,%rax
    mov $2,%rbx
    mov $3,%rdx
    mov $4,%r8
    mov $42000000,%ecx
loop:
    add %rbx,%rax
    add %rdx,%rbx
    add %r8,%rdx
    add %rax,%r8
    dec %${width === '32' ? 'ecx' : 'rcx'}
    jnz loop
    pushfq
    push %rcx
    push %r8
    push %rdx
    push %rbx
    push %rax
    mov $48,%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall
`);
assert.ifError(native.error);
assert.equal(native.status, 37);
assert.equal(native.stderr.length, 0);
const header = symbols.get('loop');
const warm = 6000000n, measured = 240000000;
const cap = mode === 'whole' ? measured : 8192;
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const rows = [];

for (let i = 0; i < trials; i++) {
  const output = [];
  const owner = bootDirect(module, bytes, (fd, b) => {
    assert.equal(fd, 1);
    output.push(Buffer.from(b));
    return b.length;
  }, true);
  owner.enableEntry();
  owner.linkedEntries();
  assert.equal(owner.run(5).code, 0);
  assert.equal(owner.context().pc, header);
  const target = owner.executionUnits() + warm;
  let bindings = 0;
  while (owner.executionUnits() < target) {
    const stop = owner.run(Number(target - owner.executionUnits()));
    if (stop.code === 6) {
      assert.ok(await owner.compilePending());
      assert.ok(++bindings < 16);
    } else assert.equal(stop.code, 0);
  }
  const entry = owner.entryWork().retired;
  assert.equal(owner.context().pc, header);
  const before = owner.work();
  const began = process.hrtime.bigint();
  for (let left = measured; left > 0;) {
    const budget = Math.min(left, cap);
    assert.equal(owner.run(budget).code, 0);
    left -= budget;
  }
  const ns = Number(process.hrtime.bigint() - began);
  const after = owner.work();
  const entryRetired = Number(owner.entryWork().retired - entry);
  const compiledRetired = Number(after.compiledRetired - before.compiledRetired);
  assert.equal(compiledRetired + entryRetired, measured);
  assert.equal(compiledRetired, bindings ? measured : 0);
  assert.equal(after.retired - before.retired, BigInt(measured));
  assert.equal(after.units - before.units, BigInt(measured));
  assert.equal(owner.context().pc, header);
  assert.equal(output.length, 0);
  let stop;
  for (let j = 0; j < 20; j++) {
    stop = owner.run(12000000);
    if (stop.code === 1) break;
    if (stop.code === 6) assert.ok(await owner.compilePending());
    else assert.equal(stop.code, 0);
  }
  assert.equal(stop?.code, 1);
  assert.equal(stop.exit, 37);
  assert.deepEqual(Buffer.concat(output), native.stdout);
  rows.push({ns, compiledRetired, entryRetired});
}
const sorted = rows.map(x => x.ns).toSorted((a, b) => a - b);
console.log(JSON.stringify({
  node: process.version, v8: process.versions.v8, compiler: digest(await readFile(compiler)),
  elf: digest(bytes), width: Number(width), mode, trials, retired: measured, calls: Math.ceil(measured / cap),
  medianNs: (sorted[Math.floor((trials - 1) / 2)] + sorted[Math.floor(trials / 2)]) / 2,
  p95Ns: sorted[Math.ceil(trials * 0.95) - 1], rows,
}));
