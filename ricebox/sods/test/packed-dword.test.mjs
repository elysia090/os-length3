import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {createElfRunner, open, run} from '../src/index.mjs';
import {assemble, module} from './runtime/support.mjs';
import {bootDirect} from './runtime/branch-dag/direct-owner.mjs';

const compiler = await readFile(process.env.SODS_WASM);
const translate = await open(compiler);
const runElf = await createElfRunner(compiler);
const options = {argv: ['guest'], env: [], randomBytes: new Uint8Array(16)};
const silent = () => assert.fail('unexpected I/O');
const exit = 'mov $60,%eax; mov $37,%edi; syscall';
const body = 'paddd %xmm15,%xmm15; paddd %xmm8,%xmm15';
const convert = 'cvtsi2sdl %ecx,%xmm15; paddd %xmm15,%xmm8';
const permute = 'pshufd $0x1b,%xmm15,%xmm15; pandn %xmm8,%xmm15; por %xmm15,%xmm8; andpd %xmm8,%xmm15; pxor %xmm15,%xmm8; paddd %xmm8,%xmm15';
const mixed = 'psubd %xmm15,%xmm8; paddd %xmm8,%xmm15';
const loop = (ops, n = 32768, counter = '%ecx', carry = 'stc') => `movdqu left(%rip),%xmm15
movdqu right(%rip),%xmm8
mov $${n},${counter}
${carry}
header: ${ops}
dec ${counter}; jnz header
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

test('packed loops resume every exact cut in the same generated function', async t => {
  const Instance = WebAssembly.Instance;
  const calls = [];
  t.mock.method(WebAssembly, 'Instance', function (module, imports) {
    if (!imports?.engine?.stack) return new Instance(module,imports);
    const engine = imports.engine;
    return new Instance(module, {...imports,engine:{...engine,stack(frame,work,reason) {
      calls.push([work,reason]);
      return engine.stack(frame,work,reason);
    }}});
  });
  for (const [ops, counter, carry] of [
    [body, '%ecx', 'stc'],
    ['pshufd $0x39,%xmm15,%xmm15', '%ecx', 'stc'],
    ['pandn %xmm8,%xmm15', '%rcx', 'clc'],
    [permute, '%ecx', 'stc'],
    ['pshufd $0x39,%xmm8,%xmm15; pandn %xmm15,%xmm15; xorpd %xmm8,%xmm15', '%rcx', 'clc'],
    [mixed, '%rcx', 'clc'],
    [convert, '%ecx', 'clc'],
    [convert, '%rcx', 'stc'],
    ['cvtsi2sdl %r9d,%xmm15; psubd %xmm15,%xmm8', '%ecx', 'mov $0x80000000,%r9d; stc'],
    ['psubd %xmm8,%xmm8; psubd %xmm15,%xmm8; paddd %xmm8,%xmm15', '%ecx', 'stc'],
  ]) {
    const count = 12289;
    const f = await assemble(loop(ops, count, counter, carry));
    const generated = bootDirect(module, f.bytes, silent);
    const reference = bootDirect(module, f.bytes, silent);
    generated.linkedEntries();
    assert.equal(generated.run(8192, true).code, 6);
    const start = generated.work();
    assert.equal(reference.run(Number(start.retired)).code, 0);
    assert.equal(generated.context().pc, f.symbols.get('header'));
    assert.deepEqual(generated.context(), reference.context());
    const compiled = await WebAssembly.compile(generated.pendingModule());
    assert.deepEqual(WebAssembly.Module.imports(compiled), [
      {module: 'engine', name: 'memory', kind: 'memory'}
    ]);
    assert.deepEqual(WebAssembly.Module.exports(compiled).map(e => e.name), ['run', 'resume']);
    assert.ok(await generated.compilePending());

    let spent = 0;
    const cost = ops.split(';').length + 2;
    const remaining = Number(generated.context().gpr[1]) * cost;
    const checkCut = (grant, aligned = false) => {
      calls.length = 0;
      assert.equal(generated.run(grant, true).code, 0);
      if (aligned) assert.equal(calls.length, 0, 'whole laps execute only the generated SIMD body');
      for (const [work,reason] of calls) {
        if (reason === 0n) assert.ok(work < BigInt(cost), 'an interior cut never interprets further full laps');
      }
      assert.equal(reference.run(grant).code, 0);
      spent += grant;
      assert.deepEqual(generated.context(), reference.context());
      const work = generated.work();
      assert.equal(work.units, reference.work().units);
      assert.equal(work.retired, reference.work().retired);
      assert.equal(work.tier1Retired - start.tier1Retired, BigInt(spent));
    };
    // Cross the DEC and branch separately, then resume into a full lap from
    // each interior position. End exactly on the natural, not-taken branch.
    for (let i = 0; i < cost; i++) checkCut(1);
    for (const laps of [1, 2, 3, 4, 5, 6, 7]) checkCut(laps * cost, true);
    for (let i = 0; i < cost; i++) checkCut(2 * cost + 1);
    for (const grant of [0, 8191, 0, 8192, 8193]) checkCut(grant);
    checkCut(remaining - spent);
    assert.equal(generated.context().gpr[1], 0n);
    assert.equal(reference.work().tier1Retired, 0n);
  }
});

test('a wrap or signed overflow in the packed loop counter preserves DEC flags', async () => {
  for (const [n, counter] of [
    [0, '%ecx'], ['0x80000400', '%ecx'], ['0x8000000000000400', '%rcx'],
    ['0x100000000', '%rcx'],
  ]) {
    const f = await assemble(loop(mixed, n, counter), false, false);
    const generated = bootDirect(module, f.bytes, silent);
    const reference = bootDirect(module, f.bytes, silent);
    generated.linkedEntries();
    assert.equal(generated.run(8192, true).code, 6);
    assert.equal(reference.run(Number(generated.work().retired)).code, 0);
    assert.ok(await generated.compilePending());
    // Choose the exact sign transition from the live counter; the hot
    // threshold is not an architectural property.
    const sign = counter === '%ecx' ? 1n << 31n : 1n << 63n;
    const distance = generated.context().gpr[1] - sign + 1n;
    const grants = distance > 0n && distance < 4096n ? [Number(distance) * 4, 1] : [7, 8193];
    for (const grant of grants) {
      assert.equal(generated.run(grant, true).code, 0);
      assert.equal(reference.run(grant).code, 0);
      assert.deepEqual(generated.context(), reference.context());
    }
  }
});

test('integer conversion observes the current signed low dword before each batched DEC', async () => {
  for (const [initial, counter] of [['0x80002000', '%ecx'], ['0x100002000', '%rcx']]) {
    const f = await assemble(loop(convert, initial, counter), false, false);
    const generated = bootDirect(module, f.bytes, silent);
    const reference = bootDirect(module, f.bytes, silent);
    generated.linkedEntries();
    assert.equal(generated.run(8192, true).code, 6);
    assert.equal(reference.run(Number(generated.work().retired)).code, 0);
    assert.ok(await generated.compilePending());
    // Reach INT_MIN or dword zero first, then observe the next two values.
    const boundary = BigInt(initial) - 8192n;
    const laps = generated.context().gpr[1] - boundary;
    assert.ok(laps > 0n);
    for (const grant of [Number(laps) * 4, 8, 1, 9]) {
      assert.equal(generated.run(grant, true).code, 0);
      assert.equal(reference.run(grant).code, 0);
      assert.deepEqual(generated.context(), reference.context());
    }
  }
});

test('packed arithmetic stays private; unsupported forms and large domains remain resident', async () => {
  for (const [source, expected] of [
    [loop(body), 1],
    [loop(convert), 1],
    [loop(convert, 16384, '%rcx', 'mov $0x7fffffffffffffff,%rax; cvtsi2sdq %rax,%xmm7; stc'), 1],
    [loop('cvtsi2sdl %r9d,%xmm15', 16384, '%ecx', 'mov $0x80000000,%r9d; stc'), 1],
    [loop('cvtsi2sdl right(%rip),%xmm15'), 0],
    [loop('cvtsi2sdq %rcx,%xmm15'), 0],
    [loop(mixed, 32771, '%rcx', 'clc'), 1],
    [loop('psubd %xmm15,%xmm15; paddd %xmm8,%xmm15'), 1],
    [loop('psubd right(%rip),%xmm15'), 0],
    [loop(body, 8), 0],
    [loop(body + '; pxor %xmm8,%xmm15'), 1],
    [loop(permute), 1],
    [loop('pshufd $0x39,%xmm8,%xmm15; pandn %xmm15,%xmm15; orpd %xmm8,%xmm15'), 1],
    [loop('pshuflw $0x39,%xmm8,%xmm15'), 0],
    [loop('pand right(%rip),%xmm15'), 0],
    [loop('paddd right(%rip),%xmm15'), 0],
    [loop('paddw %xmm8,%xmm15'), 0],
    [loop(body) + '\n.bss\n.skip 65536', 0],
  ]) {
    const f = await assemble(source);
    assert.equal(f.native.status, 37);
    assert.equal(f.native.stdout.length, 40);
    const direct = [];
    assert.equal(await runElf(f.bytes, (fd, bytes) => {
      assert.equal(fd, 1);
      direct.push(Buffer.from(bytes));
      return bytes.length;
    }, options), 37);
    assert.deepEqual(Buffer.concat(direct), f.native.stdout);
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

test('direct launch offers a closed XMM loop only after a real taken lap with remaining demand', async () => {
  const cost = permute.split(';').length + 2;
  for (const count of [8, 32768]) {
    const {bytes, symbols} = await assemble(loop(permute, count), false, false);
    const owner = bootDirect(module, bytes, silent);
    const reference = bootDirect(module, bytes, silent);
    owner.linkedEntries();
    // Four setup instructions precede the observed lap.
    assert.equal(owner.run(4 + cost - 1, true).code, 0);
    assert.equal(reference.run(4 + cost - 1).code, 0);
    assert.deepEqual(owner.context(), reference.context());
    assert.equal(owner.run(1, true).code, count === 8 ? 0 : 6);
    assert.equal(reference.run(1).code, 0);
    assert.equal(owner.context().pc, symbols.get('header'));
    assert.equal(owner.context().gpr[1], BigInt(count - 1));
    assert.deepEqual(owner.context(), reference.context());
    assert.equal(owner.work().tier1Retired, 0n);
  }
});
