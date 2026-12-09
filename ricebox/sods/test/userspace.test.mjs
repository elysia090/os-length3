import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open, run} from '../src/index.mjs';
import {openUserspace, startUserspace} from '../src/userspace.mjs';
import {assemble, guest, translator} from './native-oracle.mjs';

const translate = await openUserspace(translator);
const options = {argv:['tool'], env:[], randomBytes:new Uint8Array(16)};

test('external syscall uses x86-64 words, post-PC and saved flags; a consumed stop cannot read or resume', async () => {
  const {elf} = assemble(guest(`
    mov $41,%eax; sub $1,%eax; /* no carry */
    mov $1,%edi; mov $2,%esi; mov $3,%edx; movabs $0x8123456789abcdef,%r10
    mov $5,%r8d; mov $6,%r9d; xor %r12d,%r12d; sub $1,%r12d; syscall
    next: lea next(%rip),%r12; cmp %r12,%rcx; jne bad
    test $1,%r11d; je bad; cmp $-11,%rax; jne bad
    mov $37,%edi; jmp done; bad: mov $83,%edi; done: mov $60,%eax; syscall`));
  const img = translate(elf);
  assert.deepEqual(WebAssembly.Module.imports(await img.module()), []);
  const call = await startUserspace(img, options);
  assert.equal(call.kind, 'syscall'); assert.equal(call.number, 40n);
  assert.deepEqual(call.args, [1n, 2n, 3n, 0x8123456789abcdefn, 5n, 6n]);
  assert.equal(call.memory.copyIn(call.nextPC, 1).length, 1);
  assert.equal(call.memory.prefix(call.nextPC, 1, 'write'), 0);
  assert.throws(() => call.memory.copyOut(call.nextPC, Uint8Array.of(0)), /unmapped/);
  assert.throws(() => call.resume(2n**64n), /word/);
  const last = call.resume(-11n);
  assert.throws(() => call.resume(0n), /consumed/);
  assert.throws(() => call.memory.copyIn(call.nextPC, 1), /consumed/);
  assert.equal(last.number, 60n); assert.deepEqual(last.exit(Number(last.args[0])), {kind:'exit',status:37});
  assert.throws(() => last.exit(37), /consumed/);
  await assert.rejects(run(img, () => 0, options), /syscall owner/);
  await assert.rejects(run(img.bytes, () => 0, options), /syscall owner/);
  await assert.rejects(startUserspace((await open(translator))(elf), options), /external userspace/);
});

test('a cold SYSCALL is retired once; code and results belong to the requesting instance', async () => {
  const {elf} = assemble(guest(`
    lea cold(%rip),%rax; call *%rax; mov %eax,%edi; mov $231,%eax; syscall; ud2
    cold: mov $39,%eax; syscall; add $1,%eax; ret`));
  const img = translate(elf);
  const roots = await Promise.all([startUserspace(img, options),startUserspace(img, options)]);
  assert.ok(roots.every(s => s.kind === 'need-code'));
  const work = roots.map(s=>s.resume());
  await assert.rejects(roots[0].resume(), /consumed/);
  const calls = await Promise.all(work);
  assert.ok(calls.every(s => s.kind === 'syscall' && s.number === 39n));
  for (const [i,call] of calls.entries()) {
    let stop = call.resume(BigInt(36 + i));
    while (stop.kind === 'need-code') stop = await stop.resume();
    assert.equal(stop.number, 231n); assert.equal(stop.args[0], BigInt(37 + i));
    assert.deepEqual(stop.exit(37 + i), {kind:'exit',status:37+i});
  }
  assert.ok(img.work.compiled > 0); assert.ok(img.work.links > img.work.compiled);
});

test('external clock calls have no standalone clock port and resume only via the syscall owner', async()=>{
  const f=assemble(guest(`mov $228,%eax; xor %edi,%edi; lea pair(%rip),%rsi; syscall
    cmp $0,%eax; jne bad; mov pair(%rip),%edi; jmp quit; bad: mov $91,%edi; quit: mov $60,%eax; syscall`,'.data\npair: .space 16'));
  const image=translate(f.elf), module=await image.module();
  assert.ok(!WebAssembly.Module.exports(module).some(x=>x.name==='realtime'));
  assert.deepEqual(WebAssembly.Module.imports(module),[]);
  let state=await startUserspace(image,options);
  while (state.kind==='need-code') state=await state.resume();
  assert.equal(state.number,228n);
  const time=new Uint8Array(16);new DataView(time.buffer).setBigInt64(0,37n,true);
  state.memory.copyOut(state.args[1],time);
  state=state.resume(0n);
  while (state.kind==='need-code') state=await state.resume();
  assert.equal(state.number,60n); assert.equal(state.args[0],37n);
  assert.deepEqual(state.exit(37),{kind:'exit',status:37});
});
