import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import { startWitness,assemble, compare, guest, halt, translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const exit37="mov $37,%edi; "+halt;
const publish=n=>`mov $1,%edi; lea result(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall; ${exit37}`;
const word=0x1234567889abcdefn, other=0x8070605040302010n;
const asWords=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(i*8));
const native=(f)=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};

test("MOVD/Q and low-lane unpack: upper lane, aliases, extended registers and untouched flags",async()=>{
  const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d
    movups dirty(%rip),%xmm15; movabs $0x${word.toString(16)},%r12
    movd %r12d,%xmm15; movups %xmm15,result(%rip)
    movups dirty(%rip),%xmm8; movq %r12,%xmm8; movupd %xmm8,result+16(%rip)
    punpcklqdq %xmm8,%xmm8; movdqu %xmm8,result+32(%rip)
    movdqu dirty(%rip),%xmm15; punpcklqdq %xmm15,%xmm8; movups %xmm8,%xmm1
    movups %xmm1,result+48(%rip); movd %xmm1,%r12d; mov %r12,result+64(%rip)
    movq %xmm15,%r13; mov %r13,result+72(%rip)
    mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
    and $0x8d5,%r11d; mov %r11,result+80(%rip); ${publish(88)}`,
    `.data\ndirty: .quad 0x${other.toString(16)},-1\nresult: .fill 11,8,-1`));
  const a=await compare(f);assert.equal(a.status,37);
  assert.deepEqual(asWords(Buffer.concat(a.output[0])),
    [word&0xffffffffn,0n,word,0n,word,word,word,other,word&0xffffffffn,other,0x894n]);
});

test("unaligned 16-byte copy and FS-relative narrow fields preserve adjacent bytes",async()=>{
  const f=assemble(guest(`lea table(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
    mov $3,%r12d; movabs $-2,%r13; movdqu %fs:-1(%r13,%r12,2),%xmm11
    movups %xmm11,result+1(%rip); movupd result+1(%rip),%xmm13
    movd %xmm13,result+18(%rip); movq %xmm13,%r15
    movq %r15,%xmm11; movq %xmm11,result+23(%rip); ${publish(32)}`,
    ".data\ntable: .byte 91,92,93\n.byte 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15\nresult: .fill 32,1,0x51"));
  const a=await compare(f),out=Buffer.alloc(32,0x51),input=Buffer.from(Array.from({length:16},(_,i)=>i));
  input.copy(out,1);input.copy(out,18,0,4);input.copy(out,23,0,8);
  assert.deepEqual(Buffer.concat(a.output[0]),out);
});

test("the legacy XMM/m64 MOVQ spellings both clear the upper lane, including self copies",async()=>{
  const f=assemble(guest(`movups dirty(%rip),%xmm0
    .byte 0xf3,0x0f,0x7e,0xc0
    movups %xmm0,result(%rip); movdqu dirty(%rip),%xmm0
    .byte 0x66,0x0f,0xd6,0xc1
    movups %xmm1,result+16(%rip); movdqu %xmm0,result+32(%rip); ${publish(48)}`,
    `.data\ndirty: .quad 0x${word.toString(16)},-1\nresult: .zero 48`));
  const a=await compare(f);
  assert.deepEqual(asWords(Buffer.concat(a.output[0])),[word,0n,word,0n,word,(1n<<64n)-1n]);
});

const layout=(va,flags)=>`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${flags}); }
 SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${va}; .data : { *(.data) } :data }`;
test("full 4/8/16-byte accesses at page end; a missing byte commits neither a half lane nor partial memory",async()=>{
  for(const [op,width,flags,missing,store] of [
    ["movd (%r9),%xmm15",4,4,0,false], ["movq (%r9),%xmm15",8,4,0,false],
    ["movups (%r9),%xmm15",16,4,0,false], ["movups (%r9),%xmm15",16,4,1,false],
    ["movdqu (%r9),%xmm15",16,0,0,false], ["movupd %xmm15,(%r9)",16,6,0,true],
    ["movups %xmm15,(%r9)",16,6,1,true], ["movdqu %xmm15,(%r9)",16,4,0,true],
    ["movq %xmm15,(%r9)",8,6,1,true], ["movd %xmm15,(%r9)",4,6,0,true],
  ]) {
    const size=width-missing, va=0x404000-size, ok=!missing&&(flags&(store?2:4))!==0;
    const f=assemble(guest(`movabs $0x${word.toString(16)},%r8; movq %r8,%xmm15
      punpcklqdq %xmm15,%xmm15; lea last(%rip),%r9; ${op}; mov $37,%r13d; ud2`,
      `.data\nlast: .fill ${size},1,0x51`),layout(va,flags));
    assert.equal(native(f).signal,ok?"SIGILL":"SIGSEGV",op);
    // This image uses XMM15 only; it occupies the first compact lane pair.
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["after",13],["lo",22],["hi",23]]),
      {io:{write(){assert.fail("no I/O");}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.after.value,ok?37n:0n,op);
    const data=Buffer.from(e.memory.buffer,va-0x401000,size), expected=Buffer.alloc(size,0x51);
    const lanes=Buffer.alloc(16);lanes.writeBigUInt64LE(word);lanes.writeBigUInt64LE(word,8);
    if(ok&&store)lanes.copy(expected,0,0,width);
    assert.deepEqual(data,expected,op);
    const low=ok&&!store ? BigInt("0x"+"51".repeat(Math.min(width,8))) : word;
    const high=ok&&!store ? (width===16?0x5151515151515151n:0n) : word;
    assert.deepEqual([e.lo.value,e.hi.value],[low,high],op);
  }
});

test("correctly distinguishes unimplemented scalar/shuffle/MMX and unpack memory forms",async()=>{
  for(const op of ["movss %xmm3,%xmm4","pshufd $27,bytes(%rip),%xmm4","movq %mm2,%mm3",
                   "punpcklqdq bytes(%rip),%xmm4"]) {
    const f=assemble(guest(`${op}; ${exit37}`,".data\n.p2align 4\nbytes: .zero 16"));
    assert.equal(native(f).status,37,op);
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["after",7]]),{io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.after.value,0n,op);
  }
});

test("XMM to GPR invalidates an earlier computed JMP but a pure XMM operation does not",async()=>{
  const f=assemble(guest(`lea target(%rip),%r12; movq %r12,%xmm15; jmp *%r12; target: ${exit37}`));
  assert.equal((await compare(f)).status,37);
  const g=assemble(guest(`lea first(%rip),%r12; lea second(%rip),%r14; movq %r14,%xmm15
    movq %xmm15,%r12; jmp *%r12; first: mov $71,%edi; ${halt}; second: ${exit37}`));
  assert.equal(native(g).status,37);
  const {instance:{exports:e}}=await WebAssembly.instantiate(translate(g.elf).bytes,{io:{write(){assert.fail();}}});
  assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
});

function globalCount(bytes) {
  let at=8;
  const leb=()=>{let b,n=0,k=0;do{b=bytes[at++];n+=(b&127)*2**k;k+=7;}while(b&128);return n;};
  while(at<bytes.length){const id=bytes[at++],size=leb();if(id===6)return leb();at+=size;}
  assert.fail("no global section");
}
test("the 16-register file has exactly two i64 globals per used XMM, no allocation for unused registers",()=>{
  const count=body=>globalCount(translate(assemble(guest(body+"; "+exit37)).elf).bytes);
  const base=count("nop");
  assert.equal(count("movq %rax,%xmm15; punpcklqdq %xmm15,%xmm15"),base+2);
  assert.equal(count("movq %rax,%xmm1; movdqu %xmm1,%xmm15"),base+4);
});
