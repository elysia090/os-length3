import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble, compare, guest, halt, startWitness, translate, guestBytes, xmm} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const exit="mov $37,%edi; "+halt,put=(p,n)=>`mov $1,%eax; mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(8*i));
const layout=p=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${p}); }
  SECTIONS { . = 0x402000; .text : { *(.text) } :t . = 0x408000; .data : { *(.data) } :d }`;

test("MOVHPS/HPD and MOVLPS/LPD move exactly eight unaligned bytes and preserve the other physical half",async()=>{
  const cases=[["movlps",0],["movlpd",0],["movhps",1],["movhpd",1]];
  for(const [mn,lane] of cases){
    const f=assemble(guest(`movups seed(%rip),%xmm15; lea src+1(%rip),%r13; mov $2,%r10d
      ${mn} -8(%r13,%r10,4),%xmm15; ${mn} %xmm15,dst+1(%rip)
      movups %xmm15,after(%rip); ${put("dst",10)}; ${put("after",16)}; ${exit}`,
      ".data\nseed:.quad 11,22\nsrc:.byte 0\n.quad 0x9a1234567890cdef\ndst:.fill 10,1,0xa5\nafter:.zero 16"));
    const actual=await compare(f),b=Buffer.concat(actual.output[0]),value=0x9a1234567890cdefn;
    const expected=Buffer.alloc(10,0xa5);expected.writeBigUInt64LE(value,1);
    assert.equal(actual.status,37);assert.deepEqual(b.subarray(0,10),expected);
    assert.deepEqual(words(b.subarray(10)),lane?[11n,value]:[value,22n]);
  }
});

test("register MOVHLPS/LHPS distinguish REX.R and B and use old lanes on a self-copy or cold reentry",async()=>{
  const f=assemble(guest(`movups a(%rip),%xmm3; movups b(%rip),%xmm12; mov $2,%r12d
    again: call *slot(%rip); dec %r12d; jne again
    ${put("out",80)}; ${put("flags",8)}; ${exit}
  body: .byte 0x44,0x0f,0x12,0xe3; movups %xmm12,out(%rip)
    .byte 0x41,0x0f,0x16,0xdc; movups %xmm3,out+16(%rip)
    movups b(%rip),%xmm10; movhlps %xmm10,%xmm10; movups %xmm10,out+32(%rip)
    movups a(%rip),%xmm9; movlhps %xmm9,%xmm9; movups %xmm9,out+48(%rip)
    mov $0x7fffffff,%r14d; add $1,%r14d; movhps %xmm9,out+64(%rip); movlps %xmm10,out+72(%rip)
    ${put("out",0)}; and $0x8d5,%r11d; mov %r11,flags(%rip)
    movups a(%rip),%xmm3; movups b(%rip),%xmm12; ret`,
    ".data\na:.quad 11,22\nb:.quad 33,44\nout:.space 80\nflags:.quad 0\nslot:.quad body"));
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  const img=translate(f.elf),out=[];assert.equal(await run(img,(fd,v)=>{out.push(Buffer.from(v));return v.length;}),37);
  assert.deepEqual(Buffer.concat(out),n.stdout);assert.deepEqual(words(n.stdout),[22n,44n,11n,22n,44n,44n,11n,11n,11n,44n,0x894n]);
});

test("full eight-byte permission precedes commit; FS applies before the check",async()=>{
  for(const [mn,store,perm,bytes,ok] of [["movhps",false,4,8,true],["movlpd",true,2,8,true],
    ["movhpd",false,2,8,true],["movlps",true,4,8,false],["movhpd",false,0,8,false]]){
    const f=assemble(guest(`mov $11,%eax; movq %rax,%xmm15; mov $22,%eax; movq %rax,%xmm14; movlhps %xmm14,%xmm15
      lea target+1(%rip),%rsi; mov $0x1002,%edi; mov $158,%eax; syscall; mov $0,%r13d
      ${mn} ${store?"%xmm15,%fs:-1(%r13)":"%fs:-1(%r13),%xmm15"}; mov $1,%r12d; ${exit}`,".data\ntarget:.fill "+bytes+",1,0x51"),layout(perm));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);
    if(ok)assert.equal(n.status,37);else assert.equal(n.signal,"SIGSEGV");
    const m=observeGlobals(translate(f.elf).bytes,[["done",12]]);
    const e=(await WebAssembly.instantiate(m,{io:{write(){assert.fail();}}})).instance.exports;
    if(ok)assert.equal(startWitness(e,1,0,1),37);else assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.done.value,BigInt(ok));const initial=Buffer.alloc(bytes,0x51),expected=Buffer.from(initial),lane=mn[3]==="h"?1:0;
    if(ok&&store)expected.writeBigUInt64LE(lane?22n:11n);
    if(perm)assert.deepEqual(guestBytes(e,0x408000,bytes),expected);
    const v=[11n,22n];if(ok&&!store)v[lane]=initial.readBigUInt64LE();assert.deepEqual(xmm(e,15),v);
  }
});

test("register stores and double-register prefixes are not accepted as lane moves",async()=>{
  for(const insn of [".byte 0x0f,0x13,0xc1",".byte 0x0f,0x17,0xc1",
    ".byte 0x66,0x0f,0x12,0xc1",".byte 0x66,0x0f,0x16,0xc1",
    ".byte 0xf0,0x0f,0x16,0xc1"]){
    for(const select of [0,1]){
      const f=assemble(guest(`mov $${select},%eax; test %eax,%eax; je done; ${insn}; done: ${exit}`));
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);
      if(select)assert.equal(n.signal,"SIGILL");else assert.equal(n.status,37);
      if(select)await assert.rejects(run(translate(f.elf).bytes,()=>assert.fail()),WebAssembly.RuntimeError);
      else assert.equal(await run(translate(f.elf).bytes,()=>assert.fail()),37);
    }
  }
});

test("dword duplication from a register, itself and memory agrees with the CPU",async()=>{
  const forms=['movsldup %xmm9,%xmm2','movshdup %xmm9,%xmm2','movsldup %xmm9,%xmm9','movshdup %xmm9,%xmm9','movsldup seed(%rip),%xmm2','movshdup seed(%rip),%xmm2'];
  const body=forms.map((op,i)=>`movaps seed(%rip),%xmm9; xorps %xmm2,%xmm2; ${op}
    movups %xmm2,out+${32*i}(%rip); movups %xmm9,out+${32*i+16}(%rip)`).join('\n');
  const out=await compare(assemble(guest(`${body}; mov $1,%edi; lea out(%rip),%rsi; mov $${32*forms.length},%edx; mov $1,%eax; syscall; ${exit}`,
    `.data\n.balign 16\nseed:.long 1,0x80000002,3,0xfffffff4\nout:.zero ${32*forms.length}`)));
  assert.equal(out.status,37);
  assert.deepEqual([0,1,2,3].map(i=>Buffer.concat(out.output[0]).readUInt32LE(4*i)),[1,1,3,3]);
});

test("an FS-relative m64 load preserves the incoming flags before any following arithmetic",async()=>{
  const f=assemble(guest(`mov $0x1002,%edi; mov $16,%esi; mov $158,%eax; syscall
    movups seed(%rip),%xmm9; mov $0,%eax; sub $1,%eax
    movlps %fs:field-16(%rip),%xmm9; ${put("out",0)}; mov %r11,%r14
    movups %xmm9,out(%rip); and $0x8d5,%r14d; mov %r14,out+16(%rip); ${put("out",24)}; ${exit}`,
    ".data\nseed:.quad 19,29\nfield:.quad 0x8123456789abcdef\nout:.zero 24"));
  const a=await compare(f);assert.equal(a.status,37);
  assert.deepEqual(words(Buffer.concat(a.output[0])),[0x8123456789abcdefn,29n,0x95n]);
});
