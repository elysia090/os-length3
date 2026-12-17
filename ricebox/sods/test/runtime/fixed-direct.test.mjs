import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {open,openFixed,openDirect,run} from '../../src/index.mjs';
import {assemble} from './support.mjs';
const compiler=await readFile(process.env.SODS_WASM);
const bootArgs={argv:['sods'],env:[],randomBytes:new Uint8Array(16)};
const fixture=await assemble(`mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $1,%edx;syscall
incb text(%rip)
mov $1,%eax;mov $1,%edi;lea text(%rip),%rsi;mov $1,%edx;syscall
mov $60,%eax;mov $37,%edi;syscall
.data
text:.ascii "A"`,true);
const out=(parts)=>(fd,bytes)=>{assert.equal(fd,1);parts.push(Buffer.from(bytes));return bytes.length;};

test('run-now owners are private and admit once without ever building a reload frame',async()=>{
  const normal=await open(compiler),fixed=await openFixed(compiler);
  assert.deepEqual(fixed(fixture.bytes).bytes,normal(fixture.bytes).bytes);
  const original=WebAssembly.Instance, entries=[], calls=[];
  WebAssembly.Instance=function(...args){
    const e=new original(...args).exports;
    if(!e.sods_prepare_direct_v1) return {exports:e};
    entries.push(e.memory);
    function log(key){
      return (...args)=>{calls.push(key);return e[key](...args);};
    }
    return {exports:{...e,sods_prepare_direct_v1:log('sods_prepare_direct_v1'),
      sods_compiler:log('sods_compiler'),sods_program_load:log('sods_program_load'),
      sods_prepare_input:log('sods_prepare_input'),sods_output_pointer:log('sods_output_pointer')}};
  };
  try{
    const owner=await openDirect(compiler);
    assert.deepEqual(entries,[]);
    const a=Buffer.from(fixture.bytes),b=Buffer.from(fixture.bytes),left=[],right=[];
    const runs=[owner(a,out(left),bootArgs), owner(b,out(right),{...bootArgs,loadBias:0x700400000n})];
    a.fill(0);b.fill(0);
    assert.deepEqual(await Promise.all(runs),[37,37]);
    assert.equal(entries.length,2);assert.notEqual(entries[0],entries[1]);
    assert.deepEqual(calls,['sods_prepare_direct_v1','sods_prepare_direct_v1']);
    assert.deepEqual(Buffer.concat(left),fixture.native.stdout);
    assert.deepEqual(Buffer.concat(right),fixture.native.stdout);
  } finally {WebAssembly.Instance=original;}
});

test('declared files use a private namespace; malformed source and host abort do not poison the next run',async()=>{
  const f=await assemble(`mov $2,%eax;lea name(%rip),%rdi;xor %esi,%esi;syscall
mov %eax,%edi;xor %eax,%eax;lea data(%rip),%rsi;mov $1,%edx;syscall
mov $1,%eax;mov $1,%edi;mov $1,%edx;syscall
mov $60,%eax;mov $37,%edi;syscall
.data
name:.asciz "/input"
data:.zero 1`,false,false);
  const owner=await openDirect(compiler);
  const invalid=Buffer.from(f.bytes);invalid[0]=0;
  await assert.rejects(owner(invalid,()=>assert.fail(),bootArgs),RangeError);
  const error=new Error('host sink stopped');
  await assert.rejects(owner(fixture.bytes,()=>{throw error;},bootArgs),e=>e===error);
  for(const value of [65,66]){
    const data=Uint8Array.of(value),output=[];
    const started=owner(f.bytes,out(output),{...bootArgs,files:[{path:'/input',bytes:data}]});
    data[0]=0;
    assert.equal(await started,37);
    assert.deepEqual(Buffer.concat(output),Buffer.of(value));
  }
});

test('launch keeps argv live to entry while owning seed bytes at the call boundary',async()=>{
  const f=await assemble(`mov 8(%rsp),%rsi;mov $1,%eax;mov $1,%edi;mov $1,%edx;syscall
mov $60,%eax;mov $37,%edi;syscall`);
  const owner=await openDirect(compiler), fixed=await openFixed(compiler);
  const image=fixed(f.bytes), args={...bootArgs,argv:['a']},direct=[],baseline=[];
  const a=owner(f.bytes,out(direct),args),b=run(image,out(baseline),args);
  args.argv[0]='z';
  assert.deepEqual(await Promise.all([a,b]),[37,37]);
  assert.deepEqual(Buffer.concat(direct),Buffer.from('z'));
  assert.deepEqual(Buffer.concat(direct),Buffer.concat(baseline));
});

test('Fixed needs the current packet export before admitting a source', async t => {
  const Native=WebAssembly.Instance;
  t.mock.method(WebAssembly,'Instance',function(module,imports){
    const result=new Native(module,imports);
    if(!result.exports.sods_prepare_input) return result;
    return {exports:{...result.exports,sods_entry_packet:undefined,
      sods_source_begin(){assert.fail('an incompatible compiler must not receive the ELF');}}};
  });
  await assert.rejects(openFixed(compiler),
    {name:'TypeError',message:'incompatible Sods fixed entry compiler'});
});

test('Fixed binds and wraps a real portable packet with zero generated functions', async t => {
  const f=await assemble('push $37; pop %rdi; push $60; pop %rax; syscall; ud2');
  assert.ifError(f.native.error);
  assert.equal(f.native.status,37);
  const Native=WebAssembly.Instance,headers=[];
  t.mock.method(WebAssembly,'Instance',function(module,imports){
    const result=new Native(module,imports),e=result.exports;
    if(!e.sods_prepare_input) return result;
    return {exports:{...e,sods_entry_packet(field){
      const value=e.sods_entry_packet(field);
      if(field===1&&value){
        const packet=new DataView(e.memory.buffer,e.sods_entry_packet(0)>>>0,value>>>0);
        headers.push([packet.getUint32(0,true),packet.getUint32(4,true),value]);
      }
      return value;
    }}};
  });
  const fixed=await openFixed(compiler),normal=await open(compiler);
  const image=fixed(f.bytes);
  assert.equal(headers.length,1);
  const [[functions,records,packetBytes]]=headers;
  assert.equal(functions,0);
  assert.ok(records>0);
  assert.equal(packetBytes,16+records);
  assert.deepEqual(image.bytes,normal(f.bytes).bytes);
  for(const input of [image,image.bytes,await image.module()])
    assert.equal(await run(input,()=>assert.fail('unexpected output'),bootArgs),f.native.status);
});
