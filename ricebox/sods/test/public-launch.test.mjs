import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {open,run} from 'sods';
import {openUserspace,startUserspace} from 'sods/userspace';
import {assemble,guest} from './elf-fixture.mjs';

const compiler=readFileSync(new URL(import.meta.resolve('sods/compiler.wasm')));
if(process.env.SODS_WASM)assert(compiler.equals(readFileSync(process.env.SODS_WASM)),"the package has another compiler");
const compile=await open(compiler),externalCompile=await openUserspace(compiler);
const seed=assemble(readFileSync(new URL('../../tslinux/test/launch-entropy.S',import.meta.url),'utf8')).elf;
const vectors=assemble(guest(`
  mov 16(%rsp),%rsi; mov $1,%eax; mov $1,%edi; mov $1,%edx; syscall
  mov 32(%rsp),%rsi; mov $1,%eax; mov $1,%edi; mov $1,%edx; syscall
  mov $37,%edi; mov $60,%eax; syscall`)).elf;
function standalone(image,options) {
  const bytes=[];
  return run(image,(fd,data)=>{assert.equal(fd,1);bytes.push(Buffer.from(data));return data.length;},options)
    .then(status=>({status,bytes:Buffer.concat(bytes)}));
}
async function external(image,options) {
  const bytes=[];
  let stop=await startUserspace(image,options);
  for(let i=0;i<1000 && stop.kind!=='exit';i++) {
    if(stop.kind==='need-code') {stop=await stop.resume();continue;}
    const [fd,p,n]=stop.args;
    if(stop.number===60n)stop=stop.exit(Number(fd&255n));
    else if(stop.number===1n && fd===1n){bytes.push(Buffer.from(stop.memory.copyIn(p,Number(n))));stop=stop.resume(n);}
    else assert.fail('ordinary output guest issued an unexpected call');
  }
  assert.equal(stop.kind,'exit');
  return {status:stop.status,bytes:Buffer.concat(bytes)};
}
const routes=[['standalone',compile,standalone],['external owner',externalCompile,external]];
for(const [name,translate,launch] of routes) {
  test(name+': an explicitly supplied seed is owned at the call boundary',async()=>{
    const image=translate(seed),buf=Buffer.from(Array.from({length:18},(_,i)=>(31+17*i)&255)).subarray(1,17);
    const original=Buffer.from(buf),completion=launch(image,{randomBytes:buf});
    buf.fill(0xfd);
    const seen=await completion;
    assert.equal(seen.status,37);assert.deepEqual(seen.bytes,original);
  });
  test(name+': one genuine entropy sample is taken before module preparation can yield',async t=>{
    const image=translate(seed), provider=globalThis.crypto, original=provider.getRandomValues;
    let calls=0,delivered;
    t.mock.method(provider,'getRandomValues',function(view) {
      const value=Reflect.apply(original,this,[view]);calls++;delivered=Buffer.from(value);return value;
    });
    const completion=launch(image,{}),callsAtReturn=calls;
    const seen=await completion;assert.equal(callsAtReturn,1);
    assert.equal(calls,1);assert.equal(seen.status,37);
    assert.equal(delivered.length,16);assert.deepEqual(seen.bytes,delivered);
  });
  test(name+': the selected vector objects survive reassignment; their entries are read on guest start',async()=>{
    const image=translate(vectors), argv=['/tool','a'],env=['b=1'];
    const options={argv,env,randomBytes:new Uint8Array(16)},completion=launch(image,options);
    options.argv=['/tool','X'];options.env=['Y=1'];argv[1]='C';env[0]='D=1';
    const seen=await completion;
    assert.equal(seen.status,37);assert.equal(seen.bytes.toString(),'CD');
  });
}
test('standalone: validate clock, writer, vector shape and seed in public order',async t=>{
  const image=compile(seed),provider=globalThis.crypto,original=provider.getRandomValues;let entropy=0;
  t.mock.method(provider,'getRandomValues',function(value){entropy++;return Reflect.apply(original,this,[value]);});
  const short=new Uint8Array(3),emit=()=>0;
  await assert.rejects(run(image,null,{realtimeMilliseconds:1,argv:null,randomBytes:short}),{name:'TypeError',message:'realtimeMilliseconds must be a synchronous clock'});
  await assert.rejects(run(image,null,{argv:null,randomBytes:short}),{name:'TypeError',message:'an output transport is required'});
  await assert.rejects(run(image,emit,{argv:null,randomBytes:short}),{name:'TypeError',message:'argv and env must be arrays'});
  await assert.rejects(run(image,emit,{argv:[],env:[],randomBytes:short}),{name:'TypeError',message:'process entropy must be exactly 16 bytes'});
  assert.equal(entropy,0);
});
test('standalone: the clock option is selected once, before yielding',async()=>{
  const image=compile(seed);let reads=0;
  const options={get realtimeMilliseconds(){reads++;return ()=>0;},randomBytes:new Uint8Array(16)};
  const completion=standalone(image,options),readsAtReturn=reads;
  const seen=await completion;assert.equal(readsAtReturn,1);assert.equal(reads,1);assert.equal(seen.status,37);assert.deepEqual(seen.bytes,Buffer.alloc(16));
});
test('standalone: a Module obtained from an owned Image crosses the same launch boundary',async()=>{
  const compiled=await compile(vectors).module(),argv=['/tool','a'],env=['b=1'];
  const options={argv,env,randomBytes:new Uint8Array(16)};
  // Only the public run() API executes the owned ELF. No exports or guest
  // runtime internals are accessed by this precompiled-module consumer.
  const completion=standalone(compiled,options);
  options.argv=['/tool','X'];options.env=['Y=1'];argv[1]='C';env[0]='D=1';
  const seen=await completion;
  assert.equal(seen.status,37);assert.equal(seen.bytes.toString(),'CD');
});
