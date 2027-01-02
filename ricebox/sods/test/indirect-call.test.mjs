import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import {assemble, compare, guest, halt, startWitness, translate, guestBytes} from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";
import { run } from "../src/index.mjs";

const exit37="mov $37,%edi; "+halt;
const save="mov %rsp,%r12; lea after(%rip),%r14";
const table=".data\n.balign 8\nslot: .quad 0\npad: .quad 0";

test("register and stack-relative indirect calls use the old operand and push the exact next PC",async()=>{
  const f=assemble(guest(`mov %rsp,%r12; xor %r13d,%r13d
    mov 8(%rsp),%r9; movzbl (%r9),%r8d; cmp $90,%r8d; je direct
    lea f1(%rip),%r11; cmp $66,%r8d; jne picked; lea f2(%rip),%r11
  picked: lea a1(%rip),%r14; call *%r11
  a1: cmp %r12,%rsp; jne bad
    lea a2(%rip),%r14; mov %r11,-8(%rsp); call *-8(%rsp)
  a2: cmp %r12,%rsp; jne bad; mov %r13d,%edi; ${halt}
  direct: call f1; call f2; jmp bad
  f1: cmp %r14,(%rsp); jne bad; add $19,%r13d; ret
  f2: cmp %r14,(%rsp); jne bad; add $23,%r13d; ret
  bad: mov $99,%edi; ${halt}`));
  const t=translate(f.elf);
  for(const [name,status] of [["A",38],["B",46]]){
    const n=spawnSync(f.file,[],{argv0:name,timeout:1000});assert.ifError(n.error);assert.equal(n.status,status);
    assert.equal(await run(t.bytes,()=>assert.fail("no I/O"),{argv:[name]}),status);
  }
});

test("FS indirect memory call uses one complete 64-bit target and the recorded continuation",async()=>{
  const f=assemble(guest(`lea slot(%rip),%rsi; mov $0x1002,%edi; mov $158,%eax; syscall
    lea word(%rip),%r10; mov %r10,slot(%rip)
    mov $-4,%rbx; mov $2,%r9d; lea after(%rip),%r14
    cmp $0,%r9d; je direct; call *%fs:(%rbx,%r9,2)
  after: ${exit37}
  direct: call word; mov $99,%edi; ${halt}
  word: cmp %r14,(%rsp); jne bad; ret; bad: mov $98,%edi; ${halt}`,table));
  assert.equal((await compare(f)).status,37);
});

test("target read, return-slot write, RSP commit and fetch have separate observable boundaries",async()=>{
  const marker=0x1122334455667788n;
  const start=`movabs $0x${marker.toString(16)},%r15; mov %r15,-8(%rsp)`;
  for(const [name,body,spMoved,stored] of [
    ["unreadable target word",`movabs $0x123456789000,%r8; ${save}; call *(%r8)`,false,false],
    ["read-only return slot",`lea readonly+8(%rip),%rsp; lea after(%rip),%r8; ${save}; call *%r8`,false,false],
    ["unmapped target with read-only slot",`lea readonly+8(%rip),%rsp; movabs $0x123456789000,%r8; ${save}; call *%r8`,false,false],
    ["canonical, unmapped fetch",`movabs $0x123456789000,%r8; ${save}; call *%r8`,true,true],
    ["mapped, nonexecutable fetch",`lea slot(%rip),%r8; ${save}; call *%r8`,true,true],
    ["register RSP targets pre-push stack",`${save}; call *%rsp`,true,true],
  ]) {
    const f=assemble(guest(start+"; "+body+"\nafter: "+exit37,table+"\n.section .rodata\nreadonly: .quad 0x"+marker.toString(16)));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV",name);
    const m=observeGlobals(translate(f.elf).bytes,[["rsp",4],["before",12],["returnPC",14]]);
    const {instance:{exports:e}}=await WebAssembly.instantiate(m,{io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError,name);
    assert.notEqual(e.before.value,0n);assert.equal(e.rsp.value,e.before.value-(spMoved?8n:0n),name);
    assert.equal(guestBytes(e,e.before.value-8n,8).readBigUInt64LE(),stored?e.returnPC.value:marker,name);
  }
});

test("CALL RSP dispatches to the old executable RSP, not the new writable return slot",async()=>{
  const script=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); w PT_LOAD FLAGS(6); x PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :t
      . = 0x403000; .data : { *(.data) } :w
      . = 0x404000; .callee : { *(.callee) } :x /DISCARD/ : { *(.note*) } }`;
  const f=assemble(guest(`mov %rsp,%r12; lea target(%rip),%rsp; mov $1,%eax; test %eax,%eax; je anchor
    call *%rsp; mov %r12,%rsp; ${exit37}
    anchor: call target; mov $99,%edi; ${halt}`,
    '.data\n.space 4096\n.section .callee,"ax"\ntarget: ret'),script);
  assert.equal((await compare(f)).status,37);
});

test("a return slot with only four writable bytes does not partially publish the return address",async()=>{
  const script=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); w PT_LOAD FLAGS(6); r PT_LOAD FLAGS(4); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :t
      . = 0x403000; .data : { *(.data) } :w . = 0x404000; .rodata : { *(.rodata) } :r
      /DISCARD/ : { *(.note*) } }`;
  const f=assemble(guest(`lea slot+8(%rip),%rsp; lea after(%rip),%r8; ${save}; call *%r8
    after: ${exit37}`,'.data\n.space 4092\nslot: .long 0x44332211\n.section .rodata\n.long 0x88776655'),script);
  assert.equal(f.elf.readBigUInt64LE(64+56+40),4096n);
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV");
  const m=observeGlobals(translate(f.elf).bytes,[["rsp",4],["before",12]]);
  const {instance:{exports:e}}=await WebAssembly.instantiate(m,{io:{write(){assert.fail("no I/O");}}});
  assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.rsp.value,0x404004n);assert.equal(e.rsp.value,e.before.value);
  assert.equal(guestBytes(e,e.rsp.value-8n,8).readBigUInt64LE(),0x8877665544332211n);
});
