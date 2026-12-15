import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {createElfRunner} from '../../src/index.mjs';
import {assemble} from './support.mjs';

const compiler = await readFile(process.env.SODS_WASM);
const launch = await createElfRunner(compiler);
const steps = 32768;

const program = `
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
    test $1,%eax
    jz even
odd:
    add %ebx,%eax
    jmp tail
.p2align 5
even:
    add $1,%eax
    jmp tail
.p2align 5
tail:
    dec %ecx
    jnz root
    jmp *%r15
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

test('the SDK joins both live arms and retains exact output after an interior cut', async t => {
  const {bytes, symbols, native} = await assemble(program);
  const Instance = WebAssembly.Instance;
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
    assert.equal(owner.sods_work(0), BigInt(6 * steps + 44));
    assert.equal(owner.sods_work(10), owner.sods_work(0));
    assert.equal(cuts, 13);
    assert.deepEqual(['root', 'odd', 'even', 'tail'].map(k =>
      owner.sods_entry_generation(symbols.get(k))), [2n, 1n, 1n, 1n]);
  } finally {
    t.mock.restoreAll();
  }
});
