import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {assemble,guest,halt,translate,startWitness} from './native-oracle.mjs';
import {run} from '../../src/index.mjs';
const layout='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .data : { *(.data) } :d }';
const base=0x100410000n, input=Buffer.from(Array.from({length:8192},(_,i)=>(i*61+17)&255));
const native=f=>{const n=spawnSync(f.file,[],{timeout:1500});assert.ifError(n.error);assert.equal(n.signal,null);assert.equal(n.status,37);return n;};
test('one PT_LOAD has real contiguous cross-page word reads/writes, overlap and unchanged flags',async()=>{
  for(const [pop,source,dest,sp] of [[false,4092,5000,5008],[true,5000,4093,5000],[false,4093,4092,4100],[true,4092,4093,4092]]){
    const operand=pop?dest:source;
    const f=assemble(guest(`lea buf+${sp}(%rip),%rsp; lea buf+${operand}(%rip),%r12
      xor %eax,%eax; cmp $1,%eax; std; mov $39,%eax; syscall; mov %r11,before(%rip); jmp *entry(%rip)
      cold: ${pop?'popq':'pushq'} (%r12)
      mov %rsp,saved(%rip); mov $39,%eax; syscall; mov %r11,after(%rip)
      mov $1,%eax; mov $1,%edi; lea buf(%rip),%rsi; mov $8216,%edx; syscall
      mov $37,%edi; ${halt}`,
      '.data\nbuf:.byte '+input.join(',')+'\nsaved:.quad 0\nbefore:.quad 0\nafter:.quad 0\nentry:.quad cold'),layout);
    const ref=native(f), expected=Buffer.from(input);input.copy(expected,dest,source,source+8);
    assert.deepEqual(ref.stdout.subarray(0,8192),expected);
    const image=translate(f.elf),output=[],lookups=[];
    const e=(await WebAssembly.instantiate(image.bytes,{io:{write(fd,p,n){assert.equal(fd,1);output.push(Buffer.from(new Uint8Array(e.memory.buffer,p>>>0,n>>>0)));return n;}}})).instance.exports;
    // Also test public non-scalar contiguous access before execution.
    const all=e.address(base,8192n,4);assert.notEqual(all,-1);
    assert.deepEqual(Buffer.from(new Uint8Array(e.memory.buffer,all>>>0,8192)),input);
    const resume=image.connect({...e,address(a,n,p){lookups.push([a,n,p]);return e.address(a,n,p);}});
    assert.equal(startWitness(e,1,0,1),-2);assert.equal(await resume(),37);
    assert.deepEqual(Buffer.concat(output),ref.stdout);
    assert.deepEqual(lookups.slice(0,2),[[base+BigInt(source),8n,4],[base+BigInt(dest),8n,2]]);
    const out=Buffer.concat(output);assert.equal(out.readBigUInt64LE(8192),base+BigInt(pop?sp+8:sp-8));
    assert.equal(out.readBigUInt64LE(8200)&0xcd5n,0x495n);assert.equal(out.readBigUInt64LE(8208),out.readBigUInt64LE(8200));
    assert.ok(e.sods_work(9)>0n,'the actual generated stack operation retires');
    assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
  }
});

test('adjacent PT_LOADs with equal permissions remain distinct full-word lookup domains',async()=>{
  const script='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .a : { *(.a) } :a . = 0x100411000; .b : { *(.b) } :b }';
  for(const pop of [false,true]){
    const f=assemble(guest(`lea left+512(%rip),%rsp; lea left+4092(%rip),%r12; xor %eax,%eax; cmp $1,%eax; std; jmp *entry(%rip)
      cold:${pop?'popq':'pushq'} (%r12); mov $1,%r15d; mov $37,%edi; ${halt}`,
      '.section .a,"aw"\nleft:.fill 4096,1,0x59\n.section .b,"aw"\nright:.fill 4088,1,0xa3\nentry:.quad cold'),script);
    native(f); // Native page semantics are broader than this declared API profile.
    const image=translate(f.elf),e=(await WebAssembly.instantiate(image.bytes,{io:{write(){assert.fail();}}})).instance.exports;
    const snapshot=()=>[base,base+4096n].map(a=>Buffer.from(new Uint8Array(e.memory.buffer,e.address(a,4096n,4)>>>0,4096)));
    const before=snapshot(),lookups=[];
    assert.equal(e.address(base+4092n,8n,4),-1);
    const resume=image.connect({...e,address(a,n,p){lookups.push([a,n,p]);return e.address(a,n,p);}});
    assert.equal(startWitness(e,1,0,1),-2);await assert.rejects(resume(),WebAssembly.RuntimeError);
    assert.deepEqual(lookups,pop?[[base+512n,8n,4],[base+4092n,8n,2]]:[[base+4092n,8n,4]]);
    assert.equal(e.g4.value,base+512n);assert.equal(e.g15.value,0n);assert.equal(e.rflags.value&0xcd5n,0x495n);
    assert.deepEqual(snapshot(),before);
  }
});

test('address-size override is rejected only when a memory-stack instruction is reached',async()=>{
  for(const opcode of ['0x67,0xff,0x36','0x67,0x8f,0x06'])for(const skip of [false,true]){
    const f=assemble(guest(`lea data(%rip),%rsi; ${skip?'jmp after;':''} .byte ${opcode}; after:mov $37,%edi; ${halt}`,'.data\ndata:.quad 0'));
    native(f);const image=translate(f.elf);
    if(skip)assert.equal(await run(image,()=>assert.fail()),37);
    else await assert.rejects(run(image,()=>assert.fail()),WebAssembly.RuntimeError);
  }
});

test('resident memory-stack transfer has the same cross-page overlap semantics without a cold request',async()=>{
  for(const [pop,source,dest,sp] of [[false,4092,5000,5008],[true,5000,4093,5000],[false,4093,4092,4100],[true,4092,4093,4092]]){
    const f=assemble(guest(`lea buf+${sp}(%rip),%rsp; lea buf+${pop?dest:source}(%rip),%r12
      xor %eax,%eax; cmp $1,%eax; std; mov $39,%eax; syscall; mov %r11,before(%rip)
      ${pop?'popq':'pushq'} (%r12)
      mov %rsp,saved(%rip); mov $39,%eax; syscall; mov %r11,after(%rip)
      mov $1,%eax; mov $1,%edi; lea buf(%rip),%rsi; mov $8216,%edx; syscall
      mov $37,%edi; ${halt}`,
      '.data\nbuf:.byte '+input.join(',')+'\nsaved:.quad 0\nbefore:.quad 0\nafter:.quad 0'),layout);
    const reference=native(f),expected=Buffer.from(input);input.copy(expected,dest,source,source+8);
    assert.deepEqual(reference.stdout.subarray(0,8192),expected);
    const image=translate(f.elf),output=[];
    const e=(await WebAssembly.instantiate(image.bytes,{io:{write(fd,p,n){assert.equal(fd,1);output.push(Buffer.from(new Uint8Array(e.memory.buffer,p>>>0,n>>>0)));return n;}}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);
    assert.deepEqual(Buffer.concat(output),reference.stdout);
    assert.equal(e.sods_work(9),0n);assert.equal(e.sods_loop_request(),0n);
    assert.equal(reference.stdout.readBigUInt64LE(8192),base+BigInt(pop?sp+8:sp-8));
    assert.equal(reference.stdout.readBigUInt64LE(8200)&0xcd5n,0x495n);
    assert.equal(reference.stdout.readBigUInt64LE(8208),reference.stdout.readBigUInt64LE(8200));
  }
});

test('resident words cannot join adjacent logical mappings even when all pages permit access',async()=>{
  const script='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .a : { *(.a) } :a . = 0x100411000; .b : { *(.b) } :b }';
  for(const pop of [false,true]){
    const f=assemble(guest(`lea left+512(%rip),%rsp; lea left+4092(%rip),%r12; xor %eax,%eax; cmp $1,%eax; std
      ${pop?'popq':'pushq'} (%r12); mov $1,%r15d; mov $37,%edi; ${halt}`,
      '.section .a,"aw"\nleft:.fill 4096,1,0x59\n.section .b,"aw"\nright:.fill 4096,1,0xa3'),script);
    native(f);
    const image=translate(f.elf),e=(await WebAssembly.instantiate(image.bytes,{io:{write(){assert.fail();}}})).instance.exports;
    const snapshot=()=>[base,base+4096n].map(a=>Buffer.from(new Uint8Array(e.memory.buffer,e.address(a,4096n,4)>>>0,4096)));
    const before=snapshot();assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual(snapshot(),before);assert.equal(e.g4.value,base+512n);
    assert.equal(e.g12.value,base+4092n);assert.equal(e.g15.value,0n);assert.equal(e.rflags.value&0xcd5n,0x495n);
    assert.equal(e.sods_work(9),0n);assert.equal(e.sods_loop_request(),0n);
  }
});
