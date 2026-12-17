import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
const exit37="cld; mov $37,%edi; "+halt, hex=x=>"0x"+BigInt.asUintN(64,x).toString(16);
const dest=0xc0015a5af00d5612n,other=0x1a2b3c4dbeef8567n;
const low=(x,n)=>BigInt.asUintN(n,x);
function lane(old,x,n) {return n<32?(old&~((1n<<BigInt(n))-1n))|low(x,n):low(x,n);}
for(const sign of [false,true]) for(const bits of [8,16,32,64]) test((sign?"IMUL":"MUL")+bits+" retires both halves of the real product; CF/OF agree with BigInt",async()=>{
  const b=BigInt(bits),m=(1n<<b)-1n, rows=[], expected=[];
  const vals=[-1n,-2n,-(1n<<(b-1n)),(1n<<(b-1n))-1n,0n,1n,2n,255n,65535n,0xffffffffn,0x100000000n,0x100000001n,0x8000000000000000n,0xffffffffffffffffn,0x80000000fffffffen,0xfedadab59823aaa5n];
  for(let i=0;i<vals.length*2+4;i++){
    const reg=i===0?"a":i===1?"d":"r", a0=i===0?dest:i===1?other:lane(dest,vals[i%vals.length],bits),
      rhs=i===0?a0:i===1?other:vals[i%2===0?i%vals.length:(i*3+2)%vals.length],
      v=sign?BigInt.asIntN(bits,a0)*BigInt.asIntN(bits,rhs):low(a0,bits)*low(rhs,bits), hi=v>>b;
    const oldD=i===1?other:0x8192837465765748n;
    const a=lane(a0,v,bits===8?16:bits),d=bits===8?oldD:lane(oldD,hi,bits);
    const rn=({8:{a:"al",d:"dl",r:"r12b"},16:{a:"ax",d:"dx",r:"r12w"},32:{a:"eax",d:"edx",r:"r12d"},64:{a:"rax",d:"rdx",r:"r12"}})[bits][reg];
    expected.push([a,d,((sign?BigInt.asIntN(bits,v)!==v:hi!==0n)?0x801n:0n)|(i%2?0x400n:0n)]);
    rows.push(`movabs $${hex(a0)},%rax; movabs $${hex(oldD)},%rdx; movabs $${hex(rhs)},%r12; ${i%2?"std":"cld"}; ${sign?"imul":"mul"}${({8:"b",16:"w",32:"l",64:"q"})[bits]} %${rn}
      mov %rax,log+${24*i}(%rip); mov %rdx,log+${24*i+8}(%rip); mov $39,%eax; syscall; and $0xc01,%r11; mov %r11,log+${24*i+16}(%rip)`);
  }
  const n=rows.length*24,f=assemble(guest(rows.join("\n")+`\ncld; lea log(%rip),%rsi; mov $${n},%edx; mov $1,%edi; mov $1,%eax; syscall; `+exit37,'.data\nlog:.zero '+n));
  const {output,status}=await compare(f);assert.equal(status,37);const buf=Buffer.concat(output[0]);
  expected.forEach((r,i)=>r.forEach((v,j)=>assert.equal(buf.readBigUInt64LE(24*i+j*8),v,`MUL${bits} case ${i} word ${j}`)));
});
test("multiplication distinguishes AH from SPL with the same ModRM; both capture the old source",async()=>{
  for(const rex of [false,true]){
    const f=assemble(guest(`mov %rsp,%r15; and $-256,%rsp; or $7,%rsp; movabs $0x8acabad1deed2d03,%rax; .byte ${rex?"0x40,":""}0xf6,0xe4
      mov %r15,%rsp; mov %rax,log(%rip); mov $1,%edi; lea log(%rip),%rsi; mov $8,%edx; mov $1,%eax; syscall; `+exit37,'.data\nlog:.quad 0'));
    const {output}=await compare(f);assert.equal(Buffer.concat(output[0]).readBigUInt64LE(),0x8acabad1deed0000n+(rex?21n:135n));
  }
});
test("a short read-only source cannot partially retire either half or flags",async()=>{
  for(const ok of [false,true]){
    const size=ok?8:7,f=assemble(guest(`lea arg(%rip),%r13; movabs $${hex(dest)},%rax; movabs $${hex(other)},%rdx; cmp %r13,%r13; std; mulq (%r13); mov $1,%r12d; `+exit37,
      '.section .rodata\n.fill '+(4096-size)+',1,0\narg:.fill '+size+',1,3\n.section .guard,"a"\n.fill 4096,1,0x77'),
      'PHDRS {c PT_LOAD FLAGS(5);r PT_LOAD FLAGS(4);g PT_LOAD FLAGS(0);} SECTIONS {. = 0x401000; .text : {*(.text)} :c . = 0x408000; .rodata : {*(.rodata)} :r . = 0x409000; .guard : {*(.guard)} :g /DISCARD/ : {*(.note*)}}');
    const native=spawnSync(f.file,[],{timeout:1200});assert.ifError(native.error);
    const image=translate(f.elf),g=(await WebAssembly.instantiate(observeGlobals(image.bytes,[["ax",0],["dx",2],["after",12],["flags",16]]),{io:{write(){assert.fail();}}})).instance.exports;
    if(ok){assert.equal(native.status,37);assert.equal(startWitness(g,1,0,1),37);assert.equal(g.after.value,1n);}
    else{assert.equal(native.signal,"SIGSEGV");assert.throws(()=>startWitness(g,1,0,1),WebAssembly.RuntimeError);assert.equal(low(g.ax.value,64),dest);assert.equal(low(g.dx.value,64),other);assert.equal(g.flags.value&0xcc1n,0x440n);assert.equal(g.after.value,0n);}
  }
});
