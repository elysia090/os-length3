import type {Engine} from '../../src/sdk/engine.ts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readCompiler,assemble,instantiate,module} from './support.ts';
import {open,run} from '../../src/sdk/index.ts';
import {openUserspace,startUserspace} from '../../src/sdk/userspace.ts';

const compiler=await readCompiler();
const options={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
function state(engine: Engine) {
  const s=engine.context();
  return {...s,retired:engine.work().retired};
}

test('a first region retires in generated Wasm and preserves every finite prefix',async()=>{
  const f=await assemble(`mov $5000,%ebx
lap: lea handler(%rip),%r11
call *%r11
dec %ebx
jnz lap
mov $60,%eax
syscall
handler: mov $13,%edi
add $11,%edi
mov $9,%ecx
add %ecx,%edi
after_add: ret`);
  assert.equal(f.native.status,33);
  const generated=instantiate(module,()=>assert.fail('unexpected output'));
  const resident=instantiate(module,()=>assert.fail('unexpected output'));
  for(const e of [generated,resident])e.load(f.bytes);
  generated.compileEntries();
  // Both owners stop at the same request; only one of them answers it.
  for(const e of [generated,resident]) {
    assert.equal(e.run(45000).code,6);
    assert.equal(e.context().pc,f.symbols.get('handler'));
  }
  const before=state(generated);
  assert.deepEqual(before,state(resident));
  assert.equal(generated.work().compiledRetired,0n);
  assert.equal(generated.work().regionBuilds,1n);
  assert.equal(generated.resources().compilations,0);
  assert.equal(generated.work().regionBindings,0n);
  const bytes=generated.pendingModule();
  assert.ok(WebAssembly.validate(bytes));
  assert.ok(bytes.byteLength>8);
  assert.equal(await generated.compilePending(),true);
  assert.equal(generated.resources().compilations,1);
  assert.equal(generated.work().regionBindings,1n);
  assert.equal(generated.run(0).code,0);
  assert.deepEqual(state(generated),before,'zero budget cannot retire the first generated operation');
  for(let n=0;n<4;n++) {
    assert.equal(generated.run(1).code,0);
    assert.equal(resident.run(1).code,0);
    assert.deepEqual(state(generated),state(resident));
  }
  assert.ok(generated.work().compiledRetired>0n);
  assert.equal(resident.work().compiledRetired,0n);
  const uninterrupted=instantiate(module,()=>assert.fail('unexpected output'));
  uninterrupted.load(f.bytes);uninterrupted.compileEntries();
  assert.equal(uninterrupted.run(45000).code,6);
  assert.equal(await uninterrupted.compilePending(),true);
  assert.equal(uninterrupted.run(4).code,0);
  assert.equal(uninterrupted.work().compiledRetired,4n);
  assert.equal(uninterrupted.work().compiledEntries,1n);
  assert.deepEqual(state(uninterrupted),state(generated));
  assert.equal(generated.context().pc,f.symbols.get('after_add'));
  assert.equal(generated.run(100000).exit,f.native.status);
  let stop=resident.run(100000);
  while(stop.code===6)stop=resident.run(100000);
  assert.equal(stop.exit,f.native.status);
  assert.deepEqual(state(generated),state(resident));
});

test('an owned process earns a region that spans syscalls and continues after each',async()=>{
  const f=await assemble(`mov $10000,%ebx
lap: mov handler_cell(%rip),%r11
call *%r11
dec %ebx
jnz lap
mov $60,%eax
mov $37,%edi
syscall
handler: mov $1,%eax
mov $1,%edi
lea message(%rip),%rsi
mov $4,%edx
syscall
mov $1,%eax
mov $2,%edi
lea error(%rip),%rsi
mov $3,%edx
syscall
ret
.section .rodata
message: .byte 0,255,65,10
error: .byte 0,255,10
.balign 8
handler_cell: .quad handler`);
  assert.equal(f.native.status,37);
  const image=(await open(compiler))(f.bytes),streams: [Buffer[], Buffer[]]=[[],[]];
  assert.deepEqual(image.work,{requests:0,units:0,decoded:0,emitted:0,compiled:0,links:0});
  assert.equal(await run(image,(fd,b)=>{streams[fd-1].push(Buffer.from(b));return b.length;},options),37);
  for(let i=0;i<2;i++)assert.deepEqual(Buffer.concat(streams[i]),[f.native.stdout,f.native.stderr][i]);
  assert.ok(image.work.units>0);
  assert.equal(image.work.links,image.work.units);
  const external=(await openUserspace(compiler))(f.bytes),output: [Buffer[], Buffer[]]=[[],[]];
  let stop=await startUserspace(external,options);
  while(stop.kind!=='exit') {
    if(stop.kind==='need-code') {
      const {units,compiled,links}=external.work;
      assert.ok(units>compiled,'emission is not successful V8 compilation');
      assert.equal(links,compiled);
      stop=await stop.resume();
      assert.equal(external.work.compiled,compiled+1);
      assert.equal(external.work.links,links+1);
      continue;
    }
    assert.equal(stop.kind,'syscall');
    const [fd,at,n]=stop.args;
    if(stop.number===60n)stop=stop.exit(Number(fd));
    else { assert.equal(stop.number,1n);output[Number(fd)-1].push(Buffer.from(stop.memory.copyIn(at,Number(n))));stop=stop.resume(n); }
  }
  assert.ok(external.work.compiled>0);
  assert.equal(stop.status,37);
  for(let i=0;i<2;i++)assert.deepEqual(Buffer.concat(output[i]),[f.native.stdout,f.native.stderr][i]);
});
