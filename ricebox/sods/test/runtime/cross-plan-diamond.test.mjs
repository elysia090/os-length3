import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {createElfRunner} from '../../src/index.mjs';
import {assemble} from './support.mjs';
import {instructions} from './register-loop/shape.mjs';

const compiler = await readFile(process.env.SODS_WASM);
const launch = await createElfRunner(compiler);
const steps = 32768;

const program = (counter = 'ecx', guard = '') => `
    mov $17,%eax
    mov $3,%ebx
    mov $1,%ecx
    lea warm_even(%rip),%r15
    lea tail(%rip),%r11
    jmp *%r11
warm_even:
    mov $1,%ecx
    lea warm_odd(%rip),%r15
    lea even(%rip),%r11
    jmp *%r11
warm_odd:
    mov $1,%ecx
    lea enter(%rip),%r15
    lea odd(%rip),%r11
    jmp *%r11
enter:
    mov $${steps},%ecx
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
even_back:
    jmp tail
.p2align 5
tail:
    dec %${counter}
latch:
    jnz root
normal:
    jmp *%r15
early:
    ${guard ? 'mov $71,%ebx' : ''}
done:
    pushfq
    push %rcx
    push %rbx
    push %rax
    mov $32,%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall
`;

async function exercise(t, counter, guard, retired, admitted) {
  const {bytes, symbols, native} = await assemble(program(counter, guard));
  assert.equal(native.status, 37);
  const {Instance, compile} = WebAssembly;
  const regions = [];
  t.mock.method(WebAssembly, 'compile', function (bytes, ...args) {
    regions.push(Buffer.from(bytes));
    return Reflect.apply(compile, WebAssembly, [bytes, ...args]);
  });
  let owner, cuts = 0;
  t.mock.method(WebAssembly, 'Instance', function (...args) {
    const instance = new Instance(...args);
    const e = instance.exports;
    if (!e.sods_run_snapshot) return instance;
    owner = e;
    return {exports: {...e, sods_run_snapshot(grant, ...args) {
      if (e.sods_entry_generation(symbols.get('root')) === 2n && cuts < 13 && grant) {
        const bounds = [1, 2, 3, 4, 5, 6, 7];
        return e.sods_run_snapshot(Math.min(grant, bounds[cuts++ % bounds.length]), ...args);
      }
      return e.sods_run_snapshot(grant, ...args);
    }}};
  });
  try {
    const writes = [];
    assert.equal(await launch(bytes, (fd, data) => {
      assert.equal(fd, 1);
      writes.push(Buffer.from(data));
      return data.length;
    }, {randomBytes: new Uint8Array(16)}), native.status);
    assert.deepEqual(writes, [native.stdout]);
    assert.equal(owner.sods_work(0), BigInt(retired));
    assert.equal(owner.sods_work(10), owner.sods_work(0));
    assert.equal(cuts, admitted ? 13 : 0);
    assert.deepEqual(['root', 'odd', 'even', 'tail'].map(k =>
      owner.sods_entry_generation(symbols.get(k))), [admitted ? 2n : 1n, 1n, 1n, 1n]);
    return {symbols, regions};
  } finally {
    t.mock.restoreAll();
  }
}

test('the SDK joins both live arms and retains exact output after an interior cut', async t => {
  await exercise(t, 'ecx', '', 6 * steps + 44, true);
});

test('joined countdown exits are exact at every cursor, including a direct JE resume', async t => {
  for (const counter of ['ecx', 'rcx']) {
    const guard = `cmp $3,%${counter}; check: je early`;
    const {symbols, regions} = await exercise(t, counter, guard, 8 * (steps - 3) + 46, true);
    const labels = ['root', 'check', 'bit', 'choose', 'odd', 'odd_back', 'even', 'even_back', 'tail', 'latch'];
    const pcs = labels.map(label => symbols.get(label));
    const joined = regions.filter(b => instructions(b).tables.includes(pcs.length));
    assert.equal(joined.length, 1);
    const memory = new WebAssembly.Memory({initial: 1});
    const {instance} = await WebAssembly.instantiate(joined[0], {engine: {memory}});
    const {resume} = instance.exports;
    const ram = Buffer.from(memory.buffer, 0, 512);
    const frame = 64, cpu = 256;
    const cursor = i => {
      ram.writeUInt32LE(i, frame + 8);
      ram.writeUInt32LE(Number(pcs[i] - pcs[0]), frame + 12);
    };

    // Independent one-instruction grants always take the exact short path.
    // Reconstruct their cursors from the linked symbols, not the fast labels.
    for (let start = 0; start < pcs.length; start++) {
      for (const flags of [0x202n, 0xad7n, 0x303n]) {
        for (const c of [0n, 1n, 2n, 3n, 4n, 8n, 0x100000003n, 0x8000000000000000n]) {
          ram.fill(0x5a);
          ram.writeUInt32LE(cpu, frame);
          ram.writeBigUInt64LE(0xffffffffn, cpu);
          ram.writeBigUInt64LE(c, cpu + 8);
          ram.writeBigUInt64LE(3n, cpu + 24);
          ram.writeBigUInt64LE(pcs[start], cpu + 128);
          ram.writeBigUInt64LE(flags, cpu + 136);
          cursor(start);
          const initial = Buffer.from(ram), expected = Buffer.from(ram);
          let retired = 0;
          for (let grant = 0; grant <= 48; grant++) {
            const i = pcs.indexOf(expected.readBigUInt64LE(cpu + 128));
            if (i !== -1 && retired < grant) {
              expected.copy(ram);
              cursor(i);
              assert.equal(resume(frame, 1), 1);
              cursor(start);
              ram.copy(expected);
              retired++;
            }
            initial.copy(ram);
            assert.equal(resume(frame, grant), retired);
            assert.ok(ram.equals(expected), 'frame at ' + [counter, start, c, flags, grant]);
          }
        }
      }
    }
  }
});

test('the join forecast counts only guaranteed complete laps', async t => {
  await exercise(t, 'ecx', 'cmp $0,%ecx; je early', 8 * steps + 44, true);
  await exercise(t, 'ecx', `cmp $${steps - 3},%ecx; je early`, 8 * 3 + 46, false);
  await exercise(t, 'ecx', 'cmp $3,%cx; je early', 8 * (steps - 3) + 46, false);
  // An even accumulator reaches JE with ZF set by TEST, bypassing CMP.
  await exercise(t, 'ecx', 'test $1,%eax; jz check; cmp $3,%ecx; check: je early', 57, false);
});
