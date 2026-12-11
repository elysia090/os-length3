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
    if(!e.sods_prepare_direct) return {exports:e};
    entries.push(e.memory);
    function log(key){
      return (...args)=>{calls.push(key);return e[key](...args);};
    }
    return {exports:{...e,sods_prepare_direct:log('sods_prepare_direct'),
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
    assert.deepEqual(calls,['sods_prepare_direct','sods_prepare_direct']);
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
