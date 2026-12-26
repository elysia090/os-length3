import {globalWord} from './loader-meter.ts';
import {wasmMemory,wasmNumber,wasmWord} from './startup-observation.ts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {assemble,finish,guest,halt,leave,translate,translated,startWitness,warm,type Fixture} from './native-oracle.ts';
import {run} from '../../src/sdk/index.ts';
const layout='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .data : { *(.data) } :d }';
const base=0x100410000n, input=Buffer.from(Array.from({length:8192},(_,i)=>(i*61+17)&255));
const native=(f: Fixture)=>{const n=spawnSync(f.file,[],{timeout:1500});assert.ifError(n.error);assert.equal(n.signal,null);assert.equal(n.status,37);return n;};
test('one PT_LOAD has real contiguous cross-page word reads/writes, overlap and unchanged flags',async()=>{
  for(const [pop,source,dest,sp] of [[false,4092,5000,5008],[true,5000,4093,5000],[false,4093,4092,4100],[true,4092,4093,4092]] as const){
    const operand=pop?dest:source;
    const f=assemble(guest(`${warm('cold')}
      lea buf+${sp}(%rip),%rsp; lea buf+${operand}(%rip),%r12
      xor %eax,%eax; cmp $1,%eax; std; mov $39,%eax; syscall; mov %r11,before(%rip); jmp *entry(%rip)
      cold: ${pop?'popq':'pushq'} (%r12); ${leave}
      mov %rsp,saved(%rip); mov $39,%eax; syscall; mov %r11,after(%rip)
      mov $1,%eax; mov $1,%edi; lea buf(%rip),%rsi; mov $8216,%edx; syscall
      mov $37,%edi; ${halt}`,
      '.data\nbuf:.byte '+input.join(',')+'\nsaved:.quad 0\nbefore:.quad 0\nafter:.quad 0\nentry:.quad cold'),layout);
    const ref=native(f), expected=Buffer.from(input);input.copy(expected,dest,source,source+8);
    assert.deepEqual(ref.stdout.subarray(0,8192),expected);
    const image=translate(f.elf),output: Buffer[]=[],lookups: [bigint,bigint,number][]=[];
    const e: WebAssembly.Exports=(await WebAssembly.instantiate(image.bytes,{io:{write(fd: number,p: number,n: number): number {assert.equal(fd,1);output.push(Buffer.from(new Uint8Array(wasmMemory(e).buffer,p>>>0,n>>>0)));return n;}}})).instance.exports;
    // Also test public non-scalar contiguous access before execution.
    const all=wasmNumber(e,'address',base,8192n,4);assert.notEqual(all,-1);
    assert.deepEqual(Buffer.from(new Uint8Array(wasmMemory(e).buffer,all>>>0,8192)),input);
    const resume=image.connect({...e,address(a: bigint,n: bigint,p: number){if(a>=base&&a<base+8184n)lookups.push([a,n,p]);return wasmNumber(e,'address',a,n,p);}});
    assert.equal(await finish(startWitness(e,1,0,1),resume),37);assert(translated(e,f,'cold'));
    assert.deepEqual(Buffer.concat(output),ref.stdout);
    assert.deepEqual(lookups.slice(0,2),[[base+BigInt(source),8n,4],[base+BigInt(dest),8n,2]]);
    const out=Buffer.concat(output);assert.equal(out.readBigUInt64LE(8192),base+BigInt(pop?sp+8:sp-8));
    assert.equal(out.readBigUInt64LE(8200)&0xcd5n,0x495n);assert.equal(out.readBigUInt64LE(8208),out.readBigUInt64LE(8200));
    assert.ok(wasmWord(e,'sods_work',9)>0n,'the actual generated stack operation retires');
    assert.ok(image.work.compiled>0);assert.equal(image.work.links,image.work.compiled);
  }
});

test('adjacent PT_LOADs with equal permissions remain distinct full-word lookup domains',async()=>{
  const script='ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .a : { *(.a) } :a . = 0x100411000; .b : { *(.b) } :b }';
  for(const pop of [false,true]){
    const f=assemble(guest(`${warm('cold')}
      lea left+512(%rip),%rsp; lea left+4092(%rip),%r12; xor %eax,%eax; cmp $1,%eax; std; jmp *entry(%rip)
      cold:${pop?'popq':'pushq'} (%r12); ${leave} mov $1,%r15d; mov $37,%edi; ${halt}`,
      '.section .a,"aw"\nleft:.fill 4096,1,0x59\n.section .b,"aw"\nright:.fill 4088,1,0xa3\nentry:.quad cold'),script);
    native(f); // Native page semantics are broader than this declared API profile.
    const image=translate(f.elf),e=(await WebAssembly.instantiate(image.bytes,{io:{write(){assert.fail();}}})).instance.exports;
    const snapshot=()=>[base,base+4096n].map(a=>Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',a,4096n,4)>>>0,4096)));
    const before=snapshot(),lookups: [bigint,bigint,number][]=[];
    assert.equal(wasmNumber(e,'address',base+4092n,8n,4),-1);
    const resume=image.connect({...e,address(a: bigint,n: bigint,p: number){if(a>=base&&a<base+8184n)lookups.push([a,n,p]);return wasmNumber(e,'address',a,n,p);}});
    await assert.rejects(finish(startWitness(e,1,0,1),resume),WebAssembly.RuntimeError);assert(translated(e,f,'cold'));
    assert.deepEqual(lookups,pop?[[base+512n,8n,4],[base+4092n,8n,2]]:[[base+4092n,8n,4]]);
    assert.equal(globalWord(e,'g4'),base+512n);assert.equal(globalWord(e,'g15'),0n);assert.equal(globalWord(e,'rflags')&0xcd5n,0x495n);
    assert.deepEqual(snapshot(),before);
  }
});

test('an address-size override on a memory stack operation agrees with the CPU',async()=>{
  for(const opcode of ['0x67,0xff,0x36','0x67,0x8f,0x06'])for(const skip of [false,true]){
    const f=assemble(guest(`lea data(%rip),%rsi; ${skip?'jmp after;':''} .byte ${opcode}; after:mov $37,%edi; ${halt}`,'.data\ndata:.quad 0'));
    native(f);assert.equal(await run(translate(f.elf),()=>assert.fail()),37);
  }
});

test('resident memory-stack transfer has the same cross-page overlap semantics without a cold request',async()=>{
  for(const [pop,source,dest,sp] of [[false,4092,5000,5008],[true,5000,4093,5000],[false,4093,4092,4100],[true,4092,4093,4092]] as const){
    const f=assemble(guest(`lea buf+${sp}(%rip),%rsp; lea buf+${pop?dest:source}(%rip),%r12
      xor %eax,%eax; cmp $1,%eax; std; mov $39,%eax; syscall; mov %r11,before(%rip)
      ${pop?'popq':'pushq'} (%r12)
      mov %rsp,saved(%rip); mov $39,%eax; syscall; mov %r11,after(%rip)
      mov $1,%eax; mov $1,%edi; lea buf(%rip),%rsi; mov $8216,%edx; syscall
      mov $37,%edi; ${halt}`,
      '.data\nbuf:.byte '+input.join(',')+'\nsaved:.quad 0\nbefore:.quad 0\nafter:.quad 0'),layout);
    const reference=native(f),expected=Buffer.from(input);input.copy(expected,dest,source,source+8);
    assert.deepEqual(reference.stdout.subarray(0,8192),expected);
    const image=translate(f.elf),output: Buffer[]=[];
    const e: WebAssembly.Exports=(await WebAssembly.instantiate(image.bytes,{io:{write(fd: number,p: number,n: number): number {assert.equal(fd,1);output.push(Buffer.from(new Uint8Array(wasmMemory(e).buffer,p>>>0,n>>>0)));return n;}}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);
    assert.deepEqual(Buffer.concat(output),reference.stdout);
    assert.equal(wasmWord(e,'sods_work',9),0n);assert.equal(wasmWord(e,'sods_loop_request'),0n);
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
    const snapshot=()=>[base,base+4096n].map(a=>Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',a,4096n,4)>>>0,4096)));
    const before=snapshot();assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual(snapshot(),before);assert.equal(globalWord(e,'g4'),base+512n);
    assert.equal(globalWord(e,'g12'),base+4092n);assert.equal(globalWord(e,'g15'),0n);assert.equal(globalWord(e,'rflags')&0xcd5n,0x495n);
    assert.equal(wasmWord(e,'sods_work',9),0n);assert.equal(wasmWord(e,'sods_loop_request'),0n);
  }
});
