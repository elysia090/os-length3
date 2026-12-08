import assert from "node:assert/strict";
import test from "node:test";
import {spawnSync} from "node:child_process";
import {assemble,guest,halt,translate,startWitness} from "./native-oracle.mjs";
import {pipes} from "./native-pipes.mjs";
import {run} from "../src/index.mjs";

function rawStart(e){
  const p=e.strings(2);new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);
  new Uint8Array(e.memory.buffer,p,2).set([65,0]);return startWitness(e,1,0,2);
}
const good="mov $37,%edi; "+halt,bad="bad: mov $99,%edi; "+halt;
test("a saved memory target may resume with an unmapped RSP: no implicit push/pop or flags change",async()=>{
  const f=assemble(guest(`mov %rsp,%r15; movq $0x7519,-8(%rsp); xor %esp,%esp; mov $7,%r9d
    cmp %r9,%r9; jmp *saved(%rip); ud2
    target: jne bad; test %rsp,%rsp; jne bad; cmp $7,%r9d; jne bad
    mov %r15,%rsp; cmpq $0x7519,-8(%rsp); jne bad; ${good}; ${bad}`,'.data\nsaved:.quad target'));
  await pipes(f);const image=translate(f.elf), result=await run(image,()=>assert.fail());assert.equal(result,37);
  assert.ok(image.work.compiled>0);
});

test("FS plus SIB selects an entire 64-bit pointer; an ordinary static head needs no cold translation",async()=>{
  const f=assemble(guest(`lea word(%rip),%rsi; mov $0x1002,%edi; mov $158,%eax; syscall; test %rax,%rax; jne bad
    lea target(%rip),%rbx; mov %rsp,%r14; movabs $0x123456789abcdef,%r15
    cmp %r14,%r14; jne target; mov $9,%r9d; mov $2,%r10d; jmp *%fs:-17(%r9,%r10,4); ud2
    target: jne bad; cmp %r14,%rsp; jne bad; movabs $0x123456789abcdef,%rax; cmp %r15,%rax; jne bad; ${good}; ${bad}`,".data\nword:.quad target"));
  await pipes(f);const image=translate(f.elf);assert.equal(await run(image,()=>assert.fail()),37);
  assert.equal(image.work.requests,0);
});

test("a dynamic target is loaded anew on every step, but each new executable PC is translated once",async()=>{
  const f=assemble(guest(`lea first(%rip),%r10; mov %r10,ptr(%rip); mov $5,%r12d; xor %r13d,%r13d
    jump: inc %r13d; jmp *ptr(%rip); ud2
    first: lea second(%rip),%r10; mov %r10,ptr(%rip); jmp jump
    second: dec %r12d; jne jump; cmp $6,%r13d; jne bad; ${good}; ${bad}`,'.data\nptr:.quad 0'));
  await pipes(f);const image=translate(f.elf),raw=await image.module(),e=new WebAssembly.Instance(raw,{io:{write:()=>assert.fail()}}).exports;
  assert.equal(rawStart(e),-2);assert.equal(e.g13.value,1n);
  assert.equal(await run(image,()=>assert.fail()),37);const once={...image.work};
  assert.ok(once.compiled>0);assert.equal(await run(image,()=>assert.fail()),37);
  for(const k of ['decoded','emitted','units','compiled'])assert.equal(image.work[k],once[k]);
});

test("unreadable pointer, noncanonical, NX and unmapped targets trap without modifying the stack or guest registers",async()=>{
  for(const [operand,decl] of [['0x10000','.quad 0'],['slot(%rip)','.quad 0x4000000000000000'],
    ['slot(%rip)','.quad slot'],['slot(%rip)','.quad 0x123000'],['0x430000','.space 7']]){
    const src=guest(`mov %rsp,%r15; movq $0x5148,-8(%rsp); mov $91,%r8d; xor %r10d,%r10d
      jmp *${operand}; ud2`,'.data\nslot: '+decl);
    const script='PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x400000; .text : { *(.text) } :c . = 0x430000; .data : { *(.data) } :d }';
    const f=assemble(src,script);
    const n=spawnSync(f.file,[],{timeout:1500});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV");
    const image=translate(f.elf),m=await image.module();
    const e=new WebAssembly.Instance(m,{io:{write:()=>assert.fail()}}).exports;
    assert.throws(()=>rawStart(e),WebAssembly.RuntimeError);
    assert.equal(e.g4.value,e.g15.value);assert.equal(e.g8.value,91n);assert.equal(e.g10.value,0n);
    assert.equal(e.g16.value&0xc5n,0x44n);const at=e.address(e.g4.value-8n,8n,4);
    assert.equal(new DataView(e.memory.buffer).getBigUint64(at,true),0x5148n);
    assert.equal(image.work.requests,0);
  }
});

test("the complete 64-bit target survives a root jump and a second, cold-origin memory jump",async()=>{
  const f=assemble(guest(`mov $2,%r13d; jmp *ptr(%rip)
    late: dec %r13d; je done; jmp *ptr(%rip); done: ${good}`,'.data\nptr:.quad late'),
    'PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :c . = 0x100410000; .data : { *(.data) } :d }');
  await pipes(f);const image=translate(f.elf);
  const raw=new WebAssembly.Instance(await image.module(),{io:{write:()=>assert.fail()}}).exports;
  assert.equal(rawStart(raw),-2);assert.ok(BigInt.asUintN(64,raw.requestedPC.value)>0xffffffffn);
  assert.equal(await run(image,()=>assert.fail()),37);assert.ok(image.work.units>0);
});

test("a real high target in the first seven bytes does not excuse an unreadable eighth byte",async()=>{
  const linker=`PHDRS { code PT_LOAD FLAGS(5); table PT_LOAD FLAGS(4); }
    SECTIONS { . = 0x100401000; .text : { *(.text) } :code
    . = 0x100402000; .callee : { *(.callee) } :code . = 0x100410000; .table : { *(.table) } :table }`;
  for(const complete of [false,true]) {
    const f=assemble(guest('lea slot(%rip),%r14; jmp *(%r14)',
      '.section .callee,"ax"; '+good+'\n.section .table,"a"; .fill 4089,1,0; slot:.byte 0,0x20,0x40,0,1,0,0'+(complete?',0':'')),linker);
    const n=spawnSync(f.file,[],{timeout:1500});assert.ifError(n.error);
    const image=translate(f.elf);
    if(complete){assert.equal(n.status,37);assert.equal(await run(image,()=>assert.fail()),37);}
    else{assert.equal(n.signal,'SIGSEGV');await assert.rejects(run(image,()=>assert.fail()),WebAssembly.RuntimeError);
      assert.equal(image.work.requests,0);}
  }
});
