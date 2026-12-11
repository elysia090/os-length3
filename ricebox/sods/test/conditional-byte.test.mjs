import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const cc="o no b ae e ne be a s ns p np l ge le g".split(" "), ok="mov $37,%edi; "+halt;
const write=n=>`mov $1,%edi; lea answer(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};
const unpack=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(8*i));

test("all predicates replace only the destination byte without changing arithmetic flags or DF",async()=>{
  const instructions=[],expected=[],seen=cc.map(()=>new Set());
  for(const [a,b] of [[0,0],[0,1],[1,0],[8,2],[0x80000000,1],[0x7fffffff,0xffffffff]]) {
    const r=(a-b)>>>0,o=!!(((a^b)&(a^r))>>>31),s=!!(r>>>31),c=a<b,z=r===0;
    const p=(r&255).toString(2).split("1").length%2===1, af=!!((a^b^r)&16);
    const pairs=[o,c,z,c||z,s,p,s!==o,z||s!==o];
    for(const [i,name] of cc.entries()){
      const value=Number(pairs[i>>1]!==!!(i&1)),df=i%2,at=8*expected.length;
      const flags=BigInt(+c+4*p+16*af+64*z+128*s+1024*df+2048*o);
      seen[i].add(value);
      expected.push(0x9876543210beef00n|BigInt(value),flags);
      instructions.push(`mov $${a},%r12d; mov $${b},%r13d; cmp %r13d,%r12d; ${df?"std":"cld"}
        movabs $0x9876543210beefab,%r8; set${name} %r8b; mov %r8,answer+${at}(%rip)
        ${write(0)}; and $0xcd5,%r11d; mov %r11,answer+${at+8}(%rip)`);
    }
  }
  const n=8*expected.length; assert.ok(seen.every(x=>x.size===2));
  const r=await compare(assemble(guest(instructions.join("\n")+"\ncld; "+write(n)+"; "+ok,`.data\nanswer: .zero ${n}`)));
  assert.equal(r.status,37);assert.deepEqual(unpack(Buffer.concat(r.output[0])),expected);
});

test("AH vs SPL, ignored ModRM.reg/operand size and REX.B have distinct byte aliases",async()=>{
  const r=await compare(assemble(guest(`mov %rsp,%r15; lea -256(%rsp),%r13; mov %r13,%rsp; mov $0x78,%spl
    movabs $0x123456789abcdef0,%rax; mov %rax,%r12; mov %rax,%rbx; cmp %edi,%edi
    .byte 0x0f,0x94,0xfc; .byte 0x40,0x0f,0x95,0xf4
    .byte 0x66,0x4c,0x0f,0x94,0xfb; .byte 0x41,0x0f,0x95,0xc4
    mov %rsp,%r14; mov %r15,%rsp; and $-256,%r13; sub %r13,%r14
    mov %rax,answer(%rip); mov %r14,answer+8(%rip); mov %r12,answer+16(%rip); mov %rbx,answer+24(%rip); ${write(32)}; ${ok}`,'.data\nanswer: .zero 32')));
  assert.deepEqual(unpack(Buffer.concat(r.output[0])),
    [0x123456789abc01f0n,0n,0x123456789abcde00n,0x123456789abcde01n]);
});

const layout=(va,flags)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${flags}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :t . = ${va}; .data : { *(.data) } :d }`;
test("a true or false conditional byte is one write-only access, with unchanged neighbors on success or fault",async()=>{
  const va=0x403ffd;
  for(const flags of [2,4,6])for(const equal of [false,true]) {
    const f=assemble(guest(`lea cell(%rip),%r8; mov $1,%r9d; mov $1,%eax; cmp $${equal?1:0},%eax
      sete -1(%r8,%r9,2); mov $73,%r14d; ${ok}`,'.data\ncell: .byte 0x26,0x4b,0xf1'),layout(va,flags));
    const n=native(f),{instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["after",14],["flags",16]]),{io:{write(){assert.fail();}}});
    if(flags&2) {assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);assert.equal(e.after.value,73n);}
    else {assert.equal(n.signal,"SIGSEGV");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      assert.equal(e.after.value,0n);assert.equal(e.flags.value&0x8d5n,equal?0x44n:0n);}
    assert.deepEqual([...new Uint8Array(e.memory.buffer,va-0x401000,3)],[0x26,flags&2?Number(equal):0x4b,0xf1]);
  }
});

test("LOCK SETcc is not admitted even when its predicate is false; unselected code does not execute",async()=>{
  for(const take of [false,true])for(const memory of [false,true]) {
    const f=assemble(guest(`mov $37,%edi; mov $${Number(take)},%eax; test %eax,%eax; je done
      cmp %eax,%eax; .byte 0xf0; setne ${memory?"cell(%rip)":"%dil"}; mov $73,%edi
      done: ${halt}`,'.data\ncell: .byte 0x9b'));
    const n=native(f),{instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
    if(take){assert.equal(n.signal,"SIGILL");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);}
    else {assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);}
  }
});

test("a one-byte FS/SIB write reaches the final mapped byte without touching the following page",async()=>{
  const va=0x403ffc;
  const f=assemble(guest(`lea cell+1(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
    mov $1,%r8d; mov $1,%r9d; cmp %eax,%eax; sete %fs:-1(%r8,%r9,2)
    setne cell(%rip); ${ok}`,'.data\ncell: .byte 0x35,0x98,0xab,0x45'),layout(va,2));
  assert.equal(native(f).status,37);
  const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
  assert.equal(startWitness(e,1,0,1),37);assert.deepEqual([...new Uint8Array(e.memory.buffer,va-0x401000,4)],[0,0x98,0xab,1]);
});

test("a written AH cannot retain the old jump target; an unrelated CH preserves it",async()=>{
  const layout=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x400100; .text : { *(.text) } :t
      . = 0x410000; .other : { *(.other) } :t . = 0x412b00; .first : { *(.first) } :t }`;
  const paths=`.section .other,"ax"; other: mov $73,%edi; ${halt}
    .section .first,"ax"; first: ${ok}`;
  for(const high of ["%ah","%ch"]) {
    const f=assemble(guest(`lea first(%rip),%rax; cmp %edi,%edi; setne ${high}; jmp *%rax`,paths),layout);
    const n=native(f);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
    if(high==="%ah") {assert.equal(n.status,73);assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);}
    else {assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);}
  }
});

test("false SETcc still faults at the first unmapped byte without altering the preceding byte or flags",async()=>{
  const va=0x403fff, f=assemble(guest(`lea last(%rip),%r8; cmp %r8,%r8; setne 1(%r8)
    mov $71,%r14d; ${ok}`,'.data\nlast: .byte 0x53'),layout(va,6));
  assert.equal(native(f).signal,"SIGSEGV");
  const {instance:{exports:e}}=await WebAssembly.instantiate(
    observeGlobals(translate(f.elf).bytes,[["after",14],["flags",16]]),{io:{write(){assert.fail();}}});
  assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.after.value,0n);assert.equal(e.flags.value&0x8d5n,0x44n);
  assert.equal(new Uint8Array(e.memory.buffer)[va-0x401000],0x53);
});
