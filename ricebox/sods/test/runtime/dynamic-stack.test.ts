import {globalWord} from './loader-meter.ts';
import {wasmMemory,wasmNumber,wasmWord} from './startup-observation.ts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import type {ProgramImage} from '../../src/sdk/index.ts';
import {spawnSync,type SpawnSyncReturns} from 'node:child_process';
import {writeFileSync} from 'node:fs';
import {assemble,finish,guest,halt,leave,translate,translated,startWitness,warm,type Fixture} from './native-oracle.ts';
type Allocation='mmap'|'brk';
type Streams=[Buffer[],Buffer[]];
type Capture =
  {cold: boolean; mode: 'success'} |
  {cold: boolean; mode: 'fault'; pop: boolean; kind: Allocation; transition: 'remove'|'readonly'; expected: number[]} |
  {cold: boolean; mode: 'profile'; expected: number[]};
const fixtures: (Capture & {name: string; elf: number[]; stdout: number[]; stderr: number[]; signal: NodeJS.Signals|null})[]=[];
const records='.data\nrecord:.fill 48,1,0\nentry:.quad operation';
const value=0x8877665544332211n;
function allocation(kind: Allocation,length=8192) {
  if(kind==='mmap')return `xor %edi,%edi; mov $${length},%esi; mov $3,%edx; mov $0x22,%r10d; mov $-1,%r8; xor %r9d,%r9d; mov $9,%eax; syscall
    cmp $-4095,%rax; jae failed; mov %rax,%r13`;
  return `xor %edi,%edi; mov $12,%eax; syscall; mov %rax,%r13
    lea 4096(%r13),%rdi; mov $12,%eax; syscall; cmp %rdi,%rax; jne failed
    movabs $0x123456789abcdef,%rax; mov %rax,(%r13)
    lea ${length}(%r13),%rdi; mov $12,%eax; syscall; cmp %rdi,%rax; jne failed
    movabs $0x123456789abcdef,%rax; cmp %rax,(%r13); jne failed`;
}
function native(f: Fixture,signal: NodeJS.Signals|null=null) {
  const n=spawnSync(f.file,[],{timeout:1500});assert.ifError(n.error);assert.equal(n.signal,signal);
  if(signal===null)assert.equal(n.status,37);
  return n;
}
function save(name: string,f: Fixture,n: SpawnSyncReturns<Buffer>,extra: Capture) {
  fixtures.push({name,elf:Array.from(f.elf),stdout:Array.from(n.stdout),stderr:Array.from(n.stderr),signal:n.signal,...extra});
  if(process.env.SODS_DYNAMIC_FIXTURES)writeFileSync(process.env.SODS_DYNAMIC_FIXTURES,JSON.stringify(fixtures));
}
async function instance(image: ProgramImage,output: Streams): Promise<WebAssembly.Exports> {
  const e: WebAssembly.Exports=(await WebAssembly.instantiate(image.bytes,{io:{write(fd: number,p: number,n: number): number {assert(fd===1 || fd===2);output[fd-1].push(Buffer.from(new Uint8Array(wasmMemory(e).buffer,p>>>0,n>>>0)));return n;}}})).instance.exports;return e;
}
test('new mmap and incrementally grown brk support real in-page and cross-page stack operands on direct and cold paths',async()=>{
  for(const kind of ['mmap','brk'] as const)for(const pop of [false,true])for(const cross of [false,true])for(const cold of [false,true]) {
    const source=pop?5000:cross?4092:128,destination=pop?(cross?4093:256):5000,sp=pop?source:destination+8;
    const f=assemble(guest(`${allocation(kind)}
      movabs $${value},%rax; mov %rax,${source}(%r13)
      ${cold?warm('operation'):''}
      lea ${sp}(%r13),%rsp; lea ${pop?destination:source}(%r13),%r12
      xor %eax,%eax; cmp $1,%eax; std; mov $39,%eax; syscall; mov %r11,record+16(%rip)
      ${cold?'jmp *entry(%rip)':''}
      operation:${pop?'popq':'pushq'} (%r12); ${cold?leave:''}
      mov $39,%eax; syscall; mov %r11,record+24(%rip)
      mov %rsp,%rax; sub %r13,%rax; mov %rax,record+8(%rip)
      mov ${destination}(%r13),%rax; mov %rax,record(%rip)
      mov $1,%edi; lea record(%rip),%rsi; mov $32,%edx; mov $1,%eax; syscall
      mov $37,%edi; ${halt}
      failed:mov $99,%edi; ${halt}`,records));
    const ref=native(f),image=translate(f.elf),output: Streams=[[],[]],e=await instance(image,output),checks: [bigint,bigint,number][]=[];
    const resume=cold?image.connect({...e,address(a: bigint,n: bigint,p: number){checks.push([a,n,p]);return wasmNumber(e,'address',a,n,p);}}):null;
    const first=startWitness(e,1,0,1);
    if(cold){assert(resume);assert.equal(await finish(first,resume),37);assert(translated(e,f,'operation'));assert.ok(wasmWord(e,'sods_work',9)>0n);assert.ok(image.work.compiled>0);}
    else {assert.equal(first,37);assert.equal(wasmWord(e,'sods_work',9),0n);}
    assert.deepEqual(Buffer.concat(output[0]),ref.stdout);assert.deepEqual(Buffer.concat(output[1]),ref.stderr);
    assert.equal(ref.stdout.readBigUInt64LE(16)&0xcd5n,0x495n);assert.equal(ref.stdout.readBigUInt64LE(24),ref.stdout.readBigUInt64LE(16));
    assert.equal(ref.stdout.readBigUInt64LE(),value);assert.equal(ref.stdout.readBigUInt64LE(8),BigInt(pop?sp+8:sp-8));
    if(cold)assert.deepEqual(checks.filter(([a])=>a>=globalWord(e,'g13')&&a<globalWord(e,'g13')+8192n).slice(0,2),[[globalWord(e,'g13')+BigInt(source),8n,4],[globalWord(e,'g13')+BigInt(destination),8n,2]]);
    save(`${kind}/${pop?'pop':'push'}/${cross?'cross':'inside'}/${cold?'cold':'direct'}`,f,ref,{cold,mode:'success'});
  }
});

test('heap shrink and regrowth preserve retained pages and zero newly mapped pages',async()=>{
  for(const cold of [false,true]) {
    const f=assemble(guest(`${allocation('brk')}
      movabs $${value},%rax; mov %rax,4096(%r13)
      lea 4096(%r13),%rdi; mov $12,%eax; syscall; cmp %rdi,%rax; jne failed
      lea 8192(%r13),%rdi; mov $12,%eax; syscall; cmp %rdi,%rax; jne failed
      cmpq $0,4096(%r13); jne failed
      movabs $${value},%rax; mov %rax,4092(%r13)
      ${cold?warm('operation'):''}
      lea 5008(%r13),%rsp; lea 4092(%r13),%r12; ${cold?'jmp *entry(%rip)':''}
      operation:pushq (%r12); ${cold?leave:''}
      mov $1,%edi; lea 5000(%r13),%rsi; mov $8,%edx; mov $1,%eax; syscall
      mov $37,%edi; ${halt}
      failed:mov $99,%edi; ${halt}`,records));
    const ref=native(f),image=translate(f.elf),output: Streams=[[],[]],e=await instance(image,output),resume=cold?image.connect(e):null;
    const first=startWitness(e,1,0,1);if(cold){assert(resume);assert.equal(await finish(first,resume),37);assert(translated(e,f,'operation'));}else assert.equal(first,37);
    assert.deepEqual(Buffer.concat(output[0]),ref.stdout);assert.equal(ref.stdout.readBigUInt64LE(),value);
    save(`brk/regrow/${cold?'cold':'direct'}`,f,ref,{cold,mode:'success'});
  }
});

test('unmapped or read-only dynamic tail never partially commits a stack word',async()=>{
  for(const kind of ['mmap','brk'] as const)for(const transition of ['remove','readonly'] as const)for(const pop of [false,true])for(const cold of [false,true]) {
    // On a readonly tail, test a destination fault; a read across it is legal.
    if(transition==='readonly'&&!pop)continue;
    const op=transition==='readonly'?`lea 4096(%r13),%rdi; mov $4096,%esi; mov $1,%edx; mov $10,%eax; syscall; test %eax,%eax; jne failed`
      :kind==='brk'?`lea 4096(%r13),%rdi; mov $12,%eax; syscall; cmp %rdi,%rax; jne failed`
      :`lea 4096(%r13),%rdi; mov $4096,%esi; mov $11,%eax; syscall; test %eax,%eax; jne failed`;
    const f=assemble(guest(`${allocation(kind)}
      movabs $${value},%rax; mov %rax,512(%r13); mov %rax,4088(%r13)
      ${op}; ${cold?warm('operation'):''}
      lea 512(%r13),%rsp; lea 4092(%r13),%r12
      xor %eax,%eax; cmp $1,%eax; std; ${cold?'jmp *entry(%rip)':''}
      operation:${pop?'popq':'pushq'} (%r12); ${cold?leave:''} mov $1,%r15d; mov $37,%edi; ${halt}
      failed:mov $99,%edi; ${halt}`,records));
    const ref=native(f,'SIGSEGV'),image=translate(f.elf),e=await instance(image,[[],[]]),checks: [bigint,bigint,number][]=[];
    const resume=cold?image.connect({...e,address(a: bigint,n: bigint,p: number){checks.push([a,n,p]);return wasmNumber(e,'address',a,n,p);}}):null;
    let before: Buffer|undefined;
    if(cold){assert(resume);const first=startWitness(e,1,0,1);assert.equal(first,-2);before=Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',globalWord(e,'g13'),4096n,4)>>>0,4096));await assert.rejects(finish(first,resume),WebAssembly.RuntimeError);assert(translated(e,f,'operation'));}
    else assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    const base=globalWord(e,'g13'),now=Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',base,4096n,4)>>>0,4096));
    if(before)assert.deepEqual(now,before);
    const expected=Buffer.alloc(4096);if(kind==='brk')expected.writeBigUInt64LE(0x123456789abcdefn,0);expected.writeBigUInt64LE(value,512);expected.writeBigUInt64LE(value,4088);assert.deepEqual(now,expected);
    if(transition==='remove')assert.equal(wasmNumber(e,'address',base+4096n,4096n,4),-1);
    else assert.deepEqual(Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',base+4096n,4096n,4)>>>0,4096)),Buffer.alloc(4096));
    assert.equal(globalWord(e,'g4'),base+512n);assert.equal(globalWord(e,'g12'),base+4092n);assert.equal(globalWord(e,'g15'),0n);assert.equal(globalWord(e,'rflags')&0xcd5n,0x495n);
    if(cold)assert.deepEqual(checks.filter(([a])=>a>=base&&a<base+8192n),pop?[[base+512n,8n,4],[base+4092n,8n,2]]:[[base+4092n,8n,4]]);
    save(`${kind}/${transition}/${pop?'pop':'push'}/${cold?'cold':'direct'}`,f,ref,{cold,mode:'fault',pop,kind,transition,expected:Array.from(expected)});
  }
});

test('MAP_FIXED replacement is a separate reservation, not a cross-hole logical join',async()=>{
  for(const cold of [false,true]) {
    const f=assemble(guest(`${allocation('mmap',12288)}
      movabs $${value},%rax; mov %rax,4088(%r13); mov %rax,8192(%r13)
      lea 4096(%r13),%rdi; mov $4096,%esi; mov $3,%edx; mov $0x32,%r10d; mov $-1,%r8; xor %r9d,%r9d; mov $9,%eax; syscall; cmp %rdi,%rax; jne failed
      cmpq $0,4096(%r13); jne failed
      ${cold?warm('operation'):''}
      lea 512(%r13),%rsp; lea 4092(%r13),%r12; xor %eax,%eax; cmp $1,%eax; std; ${cold?'jmp *entry(%rip)':''}
      operation:pushq (%r12); ${cold?leave:''} mov $1,%r15d; mov $37,%edi; ${halt}
      failed:mov $99,%edi; ${halt}`,records));
    const ref=native(f),image=translate(f.elf),e=await instance(image,[[],[]]),resume=cold?image.connect(e):null;
    if(cold){assert(resume);await assert.rejects(finish(startWitness(e,1,0,1),resume),WebAssembly.RuntimeError);assert(translated(e,f,'operation'));}else assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    const base=globalWord(e,'g13');assert.equal(wasmNumber(e,'address',base+4092n,8n,4),-1);assert.notEqual(wasmNumber(e,'address',base+4096n,4096n,6),-1);assert.notEqual(wasmNumber(e,'address',base+8192n,4096n,6),-1);
    assert.equal(globalWord(e,'g4'),base+512n);assert.equal(globalWord(e,'g15'),0n);assert.equal(globalWord(e,'rflags')&0xcd5n,0x495n);
    const expected=Buffer.alloc(4096);expected.writeBigUInt64LE(value,4088);assert.deepEqual(Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',base,4096n,4)>>>0,4096)),expected);
    assert.deepEqual(Buffer.from(new Uint8Array(wasmMemory(e).buffer,wasmNumber(e,'address',base+4096n,4096n,4)>>>0,4096)),Buffer.alloc(4096));
    save(`mmap/fixed-middle/${cold?'cold':'direct'}`,f,ref,{cold,mode:'profile',expected:Array.from(expected)});
  }
});
