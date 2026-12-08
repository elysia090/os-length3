import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37 = "mov $37,%edi; " + halt;
const output = size => `mov $1,%edi; lea result(%rip),%rsi; mov $${size},%edx
  mov $1,%eax; syscall; ${exit37}`;
const snapshot = mask => `mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
  mov %r11,%r10; and $${mask},%r10d`;
test("MOVZX reads exact low/high bytes or words and writes the whole destination without flags", async () => {
  const names = ["rax","rcx","rdx","rbx","rsp","rbp","rsi","rdi","r8","r15"];
  const values = names.map((_,i) => 0xdeadbeefaaa08040n + BigInt(i)*0x101n);
  const choices = [];
  ["ah","ch","dh","bh"].forEach((reg,i)=>choices.push([`movzbl %${reg},%edi`,i,8,8]));
  ["al","cl","dl","bl","spl","bpl","sil","dil","r8b","r15b"].forEach((reg,i)=>
    choices.push([`movzbl %${reg},%edi`,i,0,8]));
  ["ax","cx","dx","bx","sp","bp","si","di","r8w","r15w"].forEach((reg,i)=>
    choices.push([`movzwq %${reg},%rdi`,i,0,16]));
  choices.push(["movzbq %dil,%rdi",7,0,8],["movzwl %di,%edi",7,0,16]);
  const lines = ["mov %rsp,%r14"];
  for (const [i,[op,source]] of choices.entries()) {
    lines.push(`mov $0x7fffffff,%r13d; add $1,%r13d; movabs $-1,%rdi
      movabs $0x${values[source].toString(16)},%${names[source]}; ${op}
      mov %rdi,result+${16*i}(%rip); mov %r14,%rsp
      ${snapshot(0x8d5)}; mov %r10,result+${16*i+8}(%rip)`);
  }
  lines.push(output(16*choices.length));
  const answer = await compare(assemble(guest(lines.join("\n"),`.bss\nresult: .skip ${16*choices.length}`)));
  assert.equal(answer.status,37);
  const out = Buffer.concat(answer.output[0]);
  choices.forEach(([,reg,shift,bits],i)=>{
    assert.equal(out.readBigUInt64LE(16*i), BigInt.asUintN(bits,values[reg] >> BigInt(shift)));
    assert.equal(out.readBigUInt64LE(16*i+8),0x894n);
  });
});

test("CMP and TEST use byte-sized flags; register aliases, memory and immediates are read-only", async () => {
  const a=0xcafebabedead807fn, d=0x01020304abcdff01n, di=0x987654321000007fn;
  const samples = [
    ["cmpb $1,%al",0x7f,1],["cmpb $0x81,%ah",0x80,0x81],["cmpb %dh,%ah",0x80,0xff],
    ["cmpb %ah,%dh",0xff,0x80],["cmpb %r8b,%dil",0x7f,0x80],["cmpb %dil,%r8b",0x80,0x7f],
    ["cmpb $0xfd,byteval(%rip)",0xfd,0xfd],["cmpb byteval(%rip),%al",0x7f,0xfd],
    ["cmpb %al,byteval(%rip)",0xfd,0x7f],["testb %dh,%ah",0x80,0xff],
    ["testb %r8b,%dil",0x7f,0x80],["testb $0x40,%al",0x7f,0x40],
    ["testb $0x80,%ah",0x80,0x80],["testb $0x80,byteval(%rip)",0xfd,0x80],
    ["testb %dl,byteval(%rip)",0xfd,1]
  ];
  const stride=32, lines=[];
  for (const [i,[op]] of samples.entries()) {
    lines.push(`movabs $0x${a.toString(16)},%rax; movabs $0x${d.toString(16)},%rdx
      movabs $0x${di.toString(16)},%rdi; mov $0x80,%r8d; ${op}
      mov %rax,result+${i*stride}(%rip); mov %rdx,result+${i*stride+8}(%rip)
      mov %rdi,result+${i*stride+16}(%rip)
      ${snapshot(op.startsWith("cmp")?0x8d5:0x8c5)}; mov %r10,result+${i*stride+24}(%rip)`);
  }
  lines.push(output(stride*samples.length));
  const answer=await compare(assemble(guest(lines.join("\n"),
    `.section .rodata\nbyteval: .byte 0xfd\n.bss\nresult: .skip ${samples.length*stride}`)));
  assert.equal(answer.status,37);
  const bytes=Buffer.concat(answer.output[0]);
  for (const [i,[op,x,y]] of samples.entries()) {
    const cmp=op.startsWith("cmp"), v=cmp?(x-y)&255:x&y;
    const parity=(v.toString(2).split("1").length-1)%2===0;
    const flags=Number(cmp&&x<y) | Number(parity)<<2 | (cmp?(x^y^v)&16:0) |
      Number(v===0)<<6 | v&128 | (cmp&&((x^y)&(x^v)&128)?2048:0);
    assert.deepEqual([0,8,16,24].map(k=>bytes.readBigUInt64LE(i*stride+k)),[a,d,di,BigInt(flags)],op);
  }
});

test("the end of a protected page distinguishes 1, 2 and wider reads", async () => {
  const layout=flags=>`ENTRY(_start) PHDRS { code PT_LOAD FLAGS(5); input PT_LOAD FLAGS(${flags}); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :code . = 0x403ffe; .input : { *(.input) } :input }`;
  for (const [op,flags,success,value] of [
    ["movzwq -3(%r13,%r12,2),%r9",4,true,0xf501n],["movzbl -2(%r13,%r12,2),%r9d",4,true,0xf5n],
    ["movzbl bytes+1(%rip),%r9d",4,true,0xf5n],["cmpb $0xf5,bytes+1(%rip)",4,true,null],
    ["testb $0x80,bytes+1(%rip)",4,true,null],["movzwq bytes+1(%rip),%r9",4,false,null],
    ["movzbq bytes(%rip),%r9",0,false,null],["cmpb $1,bytes(%rip)",0,false,null],
    ["testb $1,bytes(%rip)",0,false,null]]) {
    const f=assemble(guest(`lea bytes+1(%rip),%r13; mov $1,%r12d; movabs $-1,%r9
       mov $0x7fffffff,%r15d; add $1,%r15d; ${op}; mov $37,%r8d; ud2`,
       ".section .input,\"a\",@progbits\nbytes: .byte 1,0xf5"),layout(flags));
    const native=spawnSync(f.file,[],{timeout:1000});
    assert.ifError(native.error);
    assert.equal(native.signal,success?"SIGILL":"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["dest",9],["after",8],["flags",16]]),
      {io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.after.value,success?37n:0n,op);
    assert.equal(e.dest.value,value??-1n,op);
    if (!success || op.startsWith("mov")) assert.equal(e.flags.value&0x8d5n,0x894n,op);
  }
});
test("16-bit MOVZX destinations are not misinterpreted as full GPR writes", async () => {
  const f=assemble(guest(`movabs $0x123456780000ff25,%rdi; movzbw %dil,%di; ${halt}`));
  assert.equal(spawnSync(f.file,[],{timeout:1000}).status,37);
  const {instance:{exports:e}}=await WebAssembly.instantiate(
    observeGlobals(translate(f.elf).bytes,[["dest",7]]),{io:{write(){assert.fail("unexpected I/O");}}});
  assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.dest.value,0x123456780000ff25n);
});
