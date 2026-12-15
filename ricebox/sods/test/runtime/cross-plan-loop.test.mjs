import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {createElfRunner} from '../../src/index.mjs';
import {attach, open} from '../../src/engine.mjs';
import {assemble} from './support.mjs';

const bytes = await readFile(process.env.SODS_WASM);

function makeFixture(laps, counter = "ecx") {
  return assemble(`
    mov $1,%rax
    mov $2,%rbx
    mov $3,%rdx
    mov $4,%r8
    mov $1,%ecx
    lea warm_b(%rip),%r15
    lea c(%rip),%r11
    jmp *%r11
warm_b:
    mov $1,%ecx
    lea warm_a(%rip),%r15
    lea b(%rip),%r11
    jmp *%r11
warm_a:
    mov $${laps},%ecx
    lea done(%rip),%r15
    lea a(%rip),%r11
    jmp *%r11
    .p2align 5
a:
    add %rbx,%rax
    jmp b
    .p2align 5
b:
    add %rdx,%rbx
    jmp c
    .p2align 5
c:
    add %r8,%rdx
    add %rax,%r8
    dec %${counter}
    jnz a
    jmp *%r15
done:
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
}

async function run(laps, counter) {
  const fixture = await makeFixture(laps, counter);
  assert.equal(fixture.native.status, 37);
  const launch = await createElfRunner(bytes);
  const Instance = WebAssembly.Instance;
  let owner;
  const writes = [];
  WebAssembly.Instance = function (...args) {
    const instance = new Instance(...args);
    if (instance.exports.sods_run_snapshot) owner = instance.exports;
    return instance;
  };
  try {
    const status = await launch(fixture.bytes, (fd, data) => {
      writes.push([fd, Buffer.from(data)]);
      return data.length;
    }, {randomBytes: new Uint8Array(16)});
    assert.equal(status, 37);
    assert.deepEqual(writes, [[1, fixture.native.stdout]]);
    assert.equal(owner.sods_work(10), BigInt(43 + 8 * laps));
    assert.equal(owner.sods_work(0), owner.sods_work(10));
    return ['a', 'b', 'c'].map(label => owner.sods_entry_generation(fixture.symbols.get(label)));
  } finally {
    WebAssembly.Instance = Instance;
  }
}

test('one owner replaces the closed root but keeps both live external entries', async () => {
  assert.deepEqual(await run(65536), [2n, 1n, 1n]);
});

test('a 64-bit decrement crosses the same published plan boundaries', async () => {
  assert.deepEqual(await run(65536, 'rcx'), [2n, 1n, 1n]);
});

test('a short trip count skips the extra compilation', async () => {
  assert.deepEqual(await run(8), [1n, 1n, 1n]);
});


test('a positive grant while the joined compile is outstanding rejects the old receipt', async () => {
  const laps = 4096;
  const fixture = await makeFixture(laps);
  const root = fixture.symbols.get('a');
  const chunks = [];
  let e;
  e = new WebAssembly.Instance(await open(bytes), {io: {write(fd, pointer, size) {
    assert.equal(fd, 1);
    chunks.push(Buffer.from(new Uint8Array(e.memory.buffer, pointer, size)));
    return size;
  }}}).exports;
  const owner = attach(e);
  owner.load(fixture.bytes);
  owner.linkedEntries();

  let rejected = false;
  for (let i = 0; i < 64; i++) {
    const stop = owner.run(8192);
    if (stop.code === 1) {
      assert.equal(stop.exit, 37);
      break;
    }
    assert.ok(stop.code === 0 || stop.code === 6);
    if (stop.code !== 6) continue;
    if (!rejected && stop.pc === root && owner.entry(root).generation === 1n) {
      const before = owner.work().units;
      const prepared = owner.compilePending();
      const next = owner.run(1);
      assert.equal(next.code, 0);
      assert.equal(owner.work().units, before + 1n);
      assert.equal(await prepared, false);
      assert.equal(owner.entry(root).generation, 1n);
      rejected = true;
    } else {
      assert.equal(await owner.compilePending(), true);
    }
  }
  assert.equal(rejected, true);
  assert.equal(owner.work().units, BigInt(43 + 8 * laps));
  assert.deepEqual(Buffer.concat(chunks), fixture.native.stdout);
});
