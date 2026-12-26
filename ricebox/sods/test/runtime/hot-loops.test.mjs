import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/index.mjs';
import {assemble, instantiate, module} from './support.mjs';

// Loops whose blocks are also reached on their own before the loop runs: two
// arms with a shared tail, and a chain of three blocks. Whatever regions the
// loop earns, output, retirement and every stop have to stay exact.
const launch = await openDirect(module);
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const steps = 32768;

const report = registers => `
    pushfq
    ${registers.map(r => 'push %' + r).join('\n    ')}
    mov $${8 * (registers.length + 1)},%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall
`;
// Enter one block for a single lap and come back.
const visit = (label, next) => `
    mov $1,%ecx
    lea ${next}(%rip),%r15
    lea ${label}(%rip),%r11
    jmp *%r11
${next}:`;

function diamond(laps, {counter = 'ecx', guard = '', shared = false} = {}) {
  return `
    mov $17,%eax
    mov $3,%ebx
    ${visit('tail', 'warm_even')}
    ${visit('even', 'warm_odd')}
    ${visit('odd', 'enter')}
    mov $${laps},%ecx
    lea done(%rip),%r15
    lea root(%rip),%r11
    jmp *%r11
.p2align 5
root:
    ${guard}
bit:
    test $1,%eax
choose:
    jz even
odd:
    add %ebx,%eax
odd_back:
    jmp tail
.p2align 5
even:
    add $1,%eax
    ${shared ? '' : 'even_back: jmp tail\n.p2align 5'}
tail:
    dec %${counter}
latch:
    jnz root
normal:
    jmp *%r15
early:
    ${guard ? 'mov $71,%ebx' : ''}
done:${report(['rcx', 'rbx', 'rax'])}`;
}

function chain(laps, counter = 'ecx') {
  return `
    mov $1,%rax
    mov $2,%rbx
    mov $3,%rdx
    mov $4,%r8
    ${visit('c', 'warm_b')}
    ${visit('b', 'warm_a')}
    mov $${laps},%ecx
    lea done(%rip),%r15
    lea a(%rip),%r11
    jmp *%r11
    .p2align 5
a:  add %rbx,%rax
a_back: jmp b
    .p2align 5
b:  add %rdx,%rbx
b_back: jmp c
    .p2align 5
c:  add %r8,%rdx
c_mid: add %rax,%r8
c_dec: dec %${counter}
latch: jnz a
    jmp *%r15
done:${report(['rcx', 'r8', 'rdx', 'rbx', 'rax'])}`;
}

function owner(bytes) {
  const output = [];
  const engine = instantiate(module, (fd, data) => {
    assert.equal(fd, 1);
    output.push(Buffer.from(data));
    return data.length;
  });
  engine.load(bytes);
  engine.start(options);
  return {engine, output};
}

const units = engine => Number(engine.executionUnits());

// Run until the loop has a region of its own.
async function heat(engine) {
  for (let turn = 0; turn < 64; turn++) {
    const stop = engine.run(8192);
    if (stop.code === 6) {
      assert.equal(await engine.compilePending(), true);
      return;
    }
    assert.equal(stop.code, 0);
  }
  assert.fail('the loop earned no region');
}

// A translation request consumes nothing; running on declines it.
function advance(engine, amount) {
  const goal = units(engine) + amount;
  while (units(engine) < goal) {
    assert.ok([0, 6].includes(engine.run(goal - units(engine)).code));
  }
  assert.equal(units(engine), goal);
}

async function finish(engine) {
  for (let turn = 0; turn < 200; turn++) {
    const stop = engine.run(65536);
    if (stop.code === 6) assert.equal(await engine.compilePending(), true);
    else if (stop.code !== 0) return stop;
  }
  assert.fail('the program did not end');
}

/** The program agrees with the processor and with an untranslated owner, both
 *  uninterrupted and after stops at every instruction of the loop. */
async function check(source, retired, labels) {
  const {bytes, symbols, native} = await assemble(source);
  assert.equal(native.status, 37);
  const writes = [];
  assert.equal(await launch(bytes, (fd, data) => {
    assert.equal(fd, 1);
    writes.push(Buffer.from(data));
    return data.length;
  }, options), 37);
  assert.deepEqual(Buffer.concat(writes), native.stdout);

  const reference = owner(bytes);
  if (labels) {
    const hot = owner(bytes);
    await heat(hot.engine);
    advance(reference.engine, units(hot.engine));
    assert.deepEqual(hot.engine.context(), reference.engine.context());
    const starts = new Set(), before = hot.engine.work().compiledRetired;
    for (let cut = 0; cut < 960; cut++) {
      starts.add(hot.engine.context().pc);
      for (const {engine} of [hot, reference]) advance(engine, (cut + (cut >> 4)) % 48 + 1);
      assert.deepEqual(hot.engine.context(), reference.engine.context(), 'cut ' + cut);
    }
    assert.ok(hot.engine.work().compiledRetired > before, 'the stops cut the region');
    assert.deepEqual([...starts].sort(), labels.map(label => symbols.get(label)).sort());
    assert.equal((await finish(hot.engine)).exit, 37);
    assert.equal(units(hot.engine), retired);
    assert.deepEqual(Buffer.concat(hot.output), native.stdout);
  }
  assert.equal((await finish(reference.engine)).exit, 37);
  assert.equal(units(reference.engine), retired);
  assert.equal(reference.engine.work().retired, BigInt(retired));
  assert.deepEqual(Buffer.concat(reference.output), native.stdout);
}

const arms = ['choose', 'odd', 'odd_back', 'even', 'even_back', 'tail', 'latch'];

test('a loop with two live arms is exact at every stop', async () => {
  await check(diamond(steps), 6 * steps + 44, ['bit', ...arms]);
});

test('an early exit on the counter is exact at every stop, at both widths', async () => {
  for (const counter of ['ecx', 'rcx']) {
    const guard = `cmp $3,%${counter}; check: je early`;
    await check(diamond(steps, {counter, guard}), 8 * (steps - 3) + 46,
      ['root', 'check', 'bit', ...arms]);
  }
});

test('an exit the counter does not predict leaves at the right lap', async () => {
  for (const [guard, retired] of [
    ['cmp $0,%ecx; je early', 8 * steps + 44],
    [`cmp $${steps - 3},%ecx; je early`, 8 * 3 + 46],
    ['cmp $3,%cx; je early', 8 * (steps - 3) + 46],
    // An even accumulator reaches JE with ZF set by TEST, bypassing CMP.
    ['test $1,%eax; jz check; cmp $3,%ecx; check: je early', 57],
  ]) await check(diamond(steps, {guard}), retired);
});

test('an arm that falls through into the shared tail is exact at every stop', async () => {
  const labels = arms.filter(label => label !== 'even_back');
  await check(diamond(steps, {shared: true}), 5.5 * steps + 43, ['bit', ...labels]);
  await check(diamond(1024, {shared: true}), 5.5 * 1024 + 43);
});

test('three chained blocks are exact at every stop, at both widths', async () => {
  const labels = ['a', 'a_back', 'b', 'b_back', 'c', 'c_mid', 'c_dec', 'latch'];
  for (const counter of ['ecx', 'rcx']) {
    await check(chain(65536, counter), 43 + 8 * 65536, labels);
  }
  await check(chain(8), 43 + 8 * 8);
});

test('a region may finish compiling after its process has run on', async () => {
  const laps = 4096;
  const {bytes, native} = await assemble(chain(laps));
  const {engine, output} = owner(bytes);
  let stop;
  do stop = engine.run(8192); while (stop.code === 0);
  assert.equal(stop.code, 6);
  const prepared = engine.compilePending();
  advance(engine, 1);
  assert.equal(await prepared, true);
  assert.equal((await finish(engine)).exit, 37);
  assert.ok(engine.work().compiledRetired > 0n);
  assert.equal(units(engine), 43 + 8 * laps);
  assert.deepEqual(Buffer.concat(output), native.stdout);
});
