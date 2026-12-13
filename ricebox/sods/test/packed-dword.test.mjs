import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {open, run} from '../src/index.mjs';
import {assemble, module} from './runtime/support.mjs';
import {bootDirect} from './runtime/branch-dag/direct-owner.mjs';

const translate = await open(await readFile(process.env.SODS_WASM));
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const silent = () => assert.fail('unexpected I/O');
const exit = 'mov $60,%eax; mov $37,%edi; syscall';
const body = 'paddd %xmm15,%xmm15; paddd %xmm8,%xmm15';
const loop = (ops, n = 32768) => `movdqu left(%rip),%xmm15
movdqu right(%rip),%xmm8
mov $${n},%ecx
stc
header: ${ops}
dec %ecx; jnz header
setc %bl; setz %bh; setp %al; seto %ah
sub $40,%rsp
movdqu %xmm15,(%rsp); movdqu %xmm8,16(%rsp)
stmxcsr 32(%rsp)
mov %bx,36(%rsp); mov %ax,38(%rsp)
mov $1,%eax; mov $1,%edi; mov %rsp,%rsi; mov $40,%edx; syscall
${exit}
.section .rodata
.balign 16
left:  .long 0xffffffff, 0x80000000, 0x7fffffff, 17
right: .long 0x80000001, 0xffffffff, 0, 0x7fffffff`;

test('a local packed add snapshots both operands and preserves flags and every budget cut', async () => {
  const f = await assemble(loop(body));
  const generated = bootDirect(module, f.bytes, silent);
  const reference = bootDirect(module, f.bytes, silent);
  generated.linkedEntries();
  assert.equal(generated.run(8192, true).code, 6);
  const at = generated.work().retired;
  assert.equal(reference.run(Number(at)).code, 0);
  assert.equal(generated.context().pc, f.symbols.get('header'));
  assert.deepEqual(generated.context(), reference.context());
  const compiled = await WebAssembly.compile(generated.pendingModule());
  assert.deepEqual(WebAssembly.Module.imports(compiled), [
    {module: 'engine', name: 'memory', kind: 'memory'}
  ]);
  assert.ok(await generated.compilePending());
  for (const grant of [0, 1, 1, 1, 1, 2, 3, 4, 8191, 0, 8192, 8193]) {
    assert.equal(generated.run(grant, true).code, 0);
    assert.equal(reference.run(grant).code, 0);
    assert.deepEqual(generated.context(), reference.context());
    assert.equal(generated.work().units, reference.work().units);
    assert.equal(generated.work().retired, reference.work().retired);
  }
  assert.ok(generated.work().tier1Retired > 24000n);
  assert.equal(reference.work().tier1Retired, 0n);
});

test('packed adds stay private; mixed, short and large-domain loops remain resident', async () => {
  for (const [source, expected] of [
    [loop(body), 1],
    [loop(body, 8), 0],
    [loop(body + '; pxor %xmm8,%xmm15'), 0],
    [loop('paddd right(%rip),%xmm15'), 0],
    [loop('paddw %xmm8,%xmm15'), 0],
    [loop(body) + '\n.bss\n.skip 65536', 0],
  ]) {
    const f = await assemble(source);
    assert.equal(f.native.status, 37);
    assert.equal(f.native.stdout.length, 40);
    const image = translate(f.bytes);
    for (let owner = 1; owner <= 2; owner++) {
      const chunks = [];
      assert.equal(await run(image, (fd, bytes) => {
        assert.equal(fd, 1);
        chunks.push(Buffer.from(bytes));
        return bytes.length;
      }, options), 37);
      assert.deepEqual(Buffer.concat(chunks), f.native.stdout);
      assert.equal(image.work.compiled, owner * expected);
    }
  }
});


test('a packed loop cannot move a preparation cut into a later large-domain call', async () => {
  // The linked NOP and 62 stubs put the next preparation at the turn boundary.
  // A spurious earlier offer would cut the 61-op body after its first NOP.
  const stubs = Array.from({length: 62}, (_, i) => 'f' + i);
  const nops = n => '.rept ' + n + '\nnop\n.endr';
  const f = await assemble(`mov $2000,%ecx
loop: paddd %xmm0,%xmm0; dec %ecx; jnz loop
lea begin(%rip),%r11; jmp *%r11
begin: nop
${stubs.map(name => 'call ' + name).join('\n')}
${nops(8189)}
call body
${nops(57250)}
${exit}
${stubs.map(name => name + ': ret').join('\n')}
body:
${nops(60)}
ret`);
  assert.equal(f.native.status, 37);
  assert.equal(await run(translate(f.bytes), silent, options), f.native.status);
});
