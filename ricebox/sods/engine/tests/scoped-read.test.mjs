// Exercise the real region built by the ordinary Image and an independently
// observable mapped-memory reader. Neither depends on timing or a counter
// inserted into the production code generator.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {open,run} from '../../src/index.mjs';
import {openMapped} from '../../userspace.mjs';
import {assemble,report16} from './support.mjs';
import {mappedSpace,complete} from './mapped-support.mjs';
const compiler=await readFile(process.env.SODS_WASM), translate=await open(compiler);
function asm(body,n=6000) {
  return `lea datum(%rip),%rsi
mov $${n},%ecx
xor %eax,%eax
xor %ebx,%ebx
call header
${report16}
header:
${body}
dec %ecx
jnz header
ret
.data
datum:.long 3`;
}
test('reached-read scope: every prefix equals uncached execution; failure, skipped arm, and fresh grant',async t=>{
  const image=await assemble(asm('test $1,%ecx\njz skip\nreadSite: mov (%rsi),%ebx\nskip: add %ebx,%eax'));
  const captured=[];
  const native=WebAssembly.compile;
  t.mock.method(WebAssembly,'compile',async(bytes)=>{
    const m=await native.call(WebAssembly,bytes);
    if(WebAssembly.Module.customSections(m,'sods.scoped-read.v1').length)captured.push(m);
    return m;
  });
  const chunks=[];
  const status=await run(translate(image.bytes),(fd,b)=>{assert.equal(fd,1);chunks.push(Buffer.from(b));return b.length;});
  assert.equal(status,37);
  assert.deepEqual(Buffer.concat(chunks),image.native.stdout);
  assert.equal(captured.length,1);
  const frame=64, cpu=256;
  // Non-overlapping, valid local call frame; the helper is the observable
  // authority. Return 1 preserves the old host ABI: every load is observed.
  function model(code,seed) {
    const memory=new WebAssembly.Memory({initial:1}), ram=Buffer.from(memory.buffer);
    let reads=0, value=seed, deny=false;
    const fn=new WebAssembly.Instance(captured[0], {engine:{memory,read(_m,ea,w,out){
      assert.equal(ea,0x1234n);assert.equal(w,4);
      reads++;if(deny)return 0;ram.writeBigUInt64LE(BigInt(value),out);return code;
    }}}).exports.run;
    function reset(n) {
      ram.fill(0);ram.writeUInt32LE(cpu,frame);ram.writeBigUInt64LE(image.symbols.get('header'),cpu+128);
      ram.writeBigUInt64LE(BigInt(n),cpu+8);ram.writeBigUInt64LE(0x1234n,cpu+6*8);
      ram.writeBigUInt64LE(0x202n,cpu+136);reads=0;
    }
    return {reset,deny(){deny=true;},value(n){value=n;},cut(b){
      const o=fn(frame,b);return {retired:o,reads,record:Buffer.from(ram.subarray(cpu,cpu+144)),
        last:ram.readBigUInt64LE(frame+16),pc:ram.readBigUInt64LE(cpu+128)};
    }};
  }
  const cold=model(1,3),scoped=model(2,3);
  for (const count of [100,101]) for(let budget=0;budget<=37;budget++){
    cold.reset(count);scoped.reset(count);
    const x=cold.cut(budget),y=scoped.cut(budget);
    assert.equal(y.retired,x.retired);assert.equal(y.last,x.last);assert.deepEqual(y.record,x.record);
    assert.equal(y.reads,Math.min(x.reads,1));
    if(count===100 && budget<=2)assert.equal(x.reads,0);
  }
  for(const value of [7,55]){cold.value(value);scoped.value(value);cold.reset(100);scoped.reset(100);
    const x=cold.cut(25),y=scoped.cut(25);assert.deepEqual(y.record,x.record);assert.equal(y.reads,1);}
  const refused=model(2,3);refused.deny();refused.reset(101);const fault=refused.cut(37);
  assert.equal(fault.reads,1);assert.equal(fault.pc,image.symbols.get('readSite'));
  assert.equal(fault.retired,2);assert.equal(fault.record.readBigUInt64LE(24),0n);
});
test('mapped reader observes every repeated load, including two alternating values at a single EA',async()=>{
  const n=6000,fixture=await assemble(asm('mov (%rsi),%ebx\nadd %ebx,%eax',n));
  const cpu=await openMapped(compiler),{space,entry,stack}=mappedSpace(fixture.bytes);
  const ea=fixture.symbols.get('datum'),old=space.beginRead;
  let count=0;
  space.beginRead=(at,len)=>{const ok=old(at,len);if(ok && at===ea){assert.equal(len,4n);
    new DataView(space.memory.buffer).setUint32(Number(ea),(count++%2)+1,true);}return ok;};
  const result=await complete(cpu(space,{entry,stack}));
  assert.equal(result.status,37);assert.equal(count,n);assert.ok(cpu.cacheStats().links>0);
  const bytes=Buffer.concat(result.streams[0]);
  assert.equal(bytes.readBigUInt64LE(),BigInt(3*n/2));assert.equal(bytes.readBigUInt64LE(8),2n);
});
