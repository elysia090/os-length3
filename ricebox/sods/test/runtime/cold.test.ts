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

test('a selected cold prefix retires in generated Wasm and preserves every finite prefix',async()=>{
  const f=await assemble(`lea handler(%rip),%r11
call *%r11
mov $60,%eax
syscall
handler: mov $13,%edi
add $11,%edi
mov $9,%ebx
add %ebx,%edi
cold_end: ret`);
  assert.equal(f.native.status,33);
  const generated=instantiate(module,()=>assert.fail('unexpected output'));
  const resident=instantiate(module,()=>assert.fail('unexpected output'));
  for(const e of [generated,resident])e.load(f.bytes);
  generated.compileEntries();
  for(let n=0;n<2;n++) {
    assert.equal(generated.run(1).code,0);
    assert.equal(resident.run(1).code,0);
    assert.deepEqual(state(generated),state(resident));
  }
  const before=state(generated);
  assert.equal(generated.run(1).code,6);
  assert.deepEqual(state(generated),before,'preparation retires nothing');
  assert.equal(generated.work().regionBuilds,1n);
  assert.equal(generated.work().emittedInstructions,4n);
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
  // A stop inside this first prefix resumes through resident dispatch. The
  // architectural prefixes above are equal; this does not claim a resume cursor.
  assert.equal(generated.work().compiledRetired,1n);
  assert.equal(generated.work().compiledEntries,1n);
  const uninterrupted=instantiate(module,()=>assert.fail('unexpected output'));
  uninterrupted.load(f.bytes);uninterrupted.compileEntries();
  assert.equal(uninterrupted.run(2).code,0);
  assert.equal(uninterrupted.run(1).code,6);
  assert.equal(await uninterrupted.compilePending(),true);
  assert.equal(uninterrupted.run(4).code,0);
  assert.equal(uninterrupted.work().compiledRetired,4n);
  assert.equal(uninterrupted.work().compiledEntries,1n);
  assert.deepEqual(state(uninterrupted),state(generated));
  assert.equal(generated.context().pc,f.symbols.get('cold_end'));
  assert.equal(generated.run(100).exit,f.native.status);
  assert.equal(resident.run(100).exit,f.native.status);
  assert.deepEqual(state(generated),state(resident));
});

test('owned cold entry has one real emitted unit and independent syscall continuation',async()=>{
  const f=await assemble(`mov handler_cell(%rip),%r11
call *%r11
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
  assert.equal(image.work.units,1);
  assert.equal(image.work.emitted,4);
  assert.equal(image.work.compiled,1);
  assert.equal(image.work.links,1);
  const external=(await openUserspace(compiler))(f.bytes),output: [Buffer[], Buffer[]]=[[],[]];
  let stop=await startUserspace(external,options);
  assert.equal(stop.kind,'need-code');
  assert.equal(external.work.units,1);
  assert.equal(external.work.compiled,0,'emission is not successful V8 compilation');
  assert.equal(external.work.links,0);
  stop=await stop.resume();
  assert.equal(external.work.compiled,1);
  assert.equal(external.work.links,1);
  while(stop.kind!=='exit') {
    assert.equal(stop.kind,'syscall');
    const [fd,at,n]=stop.args;
    if(stop.number===60n)stop=stop.exit(Number(fd));
    else { assert.equal(stop.number,1n);output[Number(fd)-1].push(Buffer.from(stop.memory.copyIn(at,Number(n))));stop=stop.resume(n); }
  }
  assert.equal(stop.status,37);
  for(let i=0;i<2;i++)assert.deepEqual(Buffer.concat(output[i]),[f.native.stdout,f.native.stderr][i]);
});
