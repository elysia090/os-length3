import assert from 'node:assert/strict';
import {test} from 'node:test';
import vm from 'node:vm';
import {readFile} from 'node:fs/promises';
import {openDirect} from '../../src/index.mjs';
import {assemble} from './support.mjs';

const emptyModule=Uint8Array.of(0,97,115,109,1,0,0,0);
test('resident input uses only the exact intrinsic view and snapshots before the caller can change it',async()=>{
 const foreign=vm.runInNewContext('new Uint8Array(14)');
 const buffer=Buffer.alloc(26,0xff),bad=()=>{throw Error('caller property read')};
 class Trap extends Uint8Array {get buffer(){return bad()}get byteOffset(){return bad()}get byteLength(){return bad()}slice(){return bad()}}
 for(const input of [foreign.subarray(2,10),buffer.subarray(5,13),new Trap(8)]){
  input.set(emptyModule);const p=openDirect(input);
  input.fill(255);
  assert.equal(typeof await p,'function');
 }
 const bytes=Uint8Array.from(emptyModule),pending=openDirect(bytes);
 structuredClone(bytes.buffer,{transfer:[bytes.buffer]});
 assert.equal(typeof await pending,'function');
});
test('resident input keeps type/empty/detached/SAB failure ordering and takes a stable resizable subrange',async()=>{
 await assert.rejects(openDirect(new Int8Array(emptyModule)),{name:'TypeError',message:'expected bytes'});
 await assert.rejects(openDirect(new Uint8Array()),{name:'TypeError',message:'expected nonempty attached bytes'});
 const dead=new Uint8Array(2);structuredClone(dead.buffer,{transfer:[dead.buffer]});
 let detached;try{new Uint8Array(dead.buffer,0,0)}catch(e){detached=e}
 assert.ok(detached instanceof TypeError);
 await assert.rejects(openDirect(dead),{name:detached.name,message:detached.message});
 for(const b of [new SharedArrayBuffer(0),new SharedArrayBuffer(9),vm.runInNewContext('new SharedArrayBuffer(8)')]){
  let unshared;try{Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'byteLength').get.call(b)}catch(e){unshared=e}
  assert.ok(unshared instanceof TypeError);
  await assert.rejects(openDirect(new Uint8Array(b)),{name:unshared.name,message:unshared.message});
 }
 const rab=new ArrayBuffer(24,{maxByteLength:48}),sub=new Uint8Array(rab,3,8);
 sub.set(emptyModule);const p=openDirect(sub);
 rab.resize(1);assert.equal(typeof await p,'function');
 await assert.rejects(openDirect(sub),{name:'TypeError',message:'expected nonempty attached bytes'});
});
test('a delayed replacement for the native compiler still receives an owned snapshot',async t=>{
 const compile=WebAssembly.compile,input=Uint8Array.from(emptyModule);
 let offered;
 t.mock.method(WebAssembly,'compile',async bytes=>{offered=bytes;await Promise.resolve();return compile(bytes);});
 const p=openDirect(input);input.fill(255);assert.equal(typeof await p,'function');
 assert.ok(offered instanceof Uint8Array);assert.notEqual(offered.buffer,input.buffer);
});
test('instrumented compiler preserves the original receiver and never reads an own call property',async()=>{
 const descriptor=Object.getOwnPropertyDescriptor(WebAssembly,'compile');
 const native=descriptor.value;
 const input=Uint8Array.from(emptyModule);
 let calls=0;
 async function delayed(bytes){
  assert.equal(this,WebAssembly);
  ++calls;await Promise.resolve();return native(bytes);
 }
 Object.defineProperty(delayed,'call',{get(){throw Error('caller .call read');}});
 Object.defineProperty(WebAssembly,'compile',{...descriptor,value:delayed});
 try {
  const pending=openDirect(input);input.fill(255);
  assert.equal(typeof await pending,'function');
  assert.equal(calls,1);
 } finally {
  Object.defineProperty(WebAssembly,'compile',descriptor);
 }
});
test('precompiled Modules do not need a callable compile or its getter at SDK import',async()=>{
 const descriptor=Object.getOwnPropertyDescriptor(WebAssembly,'compile');
 const mod=new WebAssembly.Module(emptyModule);
 Object.defineProperty(WebAssembly,'compile',{configurable:true,get(){throw Error('unexpected compiler access');}});
 try {
  const fresh=await import('../../src/index.mjs?precompiled-without-function');
  assert.equal(typeof await fresh.openDirect(mod),'function');
 } finally {
  Object.defineProperty(WebAssembly,'compile',descriptor);
 }
});
test('instrumentation installed before SDK evaluation cannot retain borrowed inputs',async t=>{
 const compile=WebAssembly.compile,input=Uint8Array.from(emptyModule);
 let offered;
 t.mock.method(WebAssembly,'compile',async bytes=>{
  offered=bytes;await Promise.resolve();return compile(bytes);
 });
 const late=await import('../../src/index.mjs?preinstalled-compiler');
 const pending=late.openDirect(input);input.fill(255);
 assert.equal(typeof await pending,'function');
 assert.notEqual(offered.buffer,input.buffer);
});
test('only a compilation job opens a directory, one for each runner, all from one compiled Module',async t=>{
 const mod=await WebAssembly.compile(await readFile(process.env.SODS_WASM));
 const write='mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $1,%edx;syscall';
 const exit='mov $60,%eax;mov $37,%edi;syscall';
 const data='\n.section .rodata\ntext:.ascii "A"';
 const elf=await assemble(write+'\n'+exit+data);
 const hot=await assemble('mov $50000,%ebx;lea target(%rip),%r13;again:call *%r13;dec %ebx;jnz again;'
  +write+';'+exit+'\ntarget:add %ebx,cell(%rip);xor %edx,%edx;mov $1,%dl;ret\n.data\ncell:.quad 0'+data);
 assert.equal(elf.native.status,37);
 const custom=WebAssembly.Module.customSections,Instance=WebAssembly.Instance,calls=[],dirs=[],roots=[];
 t.mock.method(WebAssembly.Module,'customSections',function(m,name){
  if(name==='sods.directory'&&m===mod)calls.push(m);
  return custom(m,name);
 });
 t.mock.method(WebAssembly,'Instance',function(m,...args){
  const i=new Instance(m,...args);
  if(m===mod)roots.push(i);
  else if(typeof i.exports.observe==='function'&&typeof i.exports.module_reserve==='function')dirs.push({m,i});
  return i;
 });
 const first=await openDirect(mod),second=await openDirect(mod);
 assert.equal(calls.length,0);assert.equal(roots.length,0);assert.equal(dirs.length,0);
 async function launch(run,fixture) {
  const output=[];const status=await run(fixture.bytes,(fd,b)=>{assert.equal(fd,1);output.push(Buffer.from(b));return b.length;},{argv:['probe'],env:[],randomBytes:new Uint8Array(16)});
  assert.equal(status,37);assert.deepEqual(Buffer.concat(output),fixture.native.stdout);
 }
 await launch(first,elf);
 assert.equal(calls.length,0);assert.equal(dirs.length,0);
 for(const run of [first,second,first])await launch(run,hot);
 assert.equal(calls.length,1);
 assert.equal(roots.length,4);assert.equal(new Set(roots.map(i=>i.exports.memory)).size,4);
 assert.equal(dirs.length,2);assert.equal(new Set(dirs.map(d=>d.m)).size,1);
 assert.equal(new Set(dirs.map(d=>d.i.exports.memory)).size,2);
});
