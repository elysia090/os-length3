import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import {assemble, compare, guest, halt, startWitness, translate, guestBytes} from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";
import { run } from "../src/index.mjs";

const sys="mov $12,%eax; syscall", query="mov $0,%edi; "+sys;
const at=n=>`lea ${n}(%r12),%rdi; ${sys}`, accepted="cmp %rdi,%rax; jne fail";
const begin=`${query}; mov %rax,%r12`, ok="mov $37,%edi; "+halt, fail="fail: mov $99,%edi; "+halt;
const finish=body=>guest(`${begin}; ${body}; ${ok}; ud2; ${fail}`);

test("raw brk is exact; subpage shrink preserves data, removed then regrown pages are zero",async()=>{
  const f=assemble(finish(`lea -1(%r12),%rdi; ${sys}; cmp %r12,%rax; jne fail
    movabs $0x8000000000000000,%rdi; ${sys}; cmp %r12,%rax; jne fail
    ${at(4097)}; ${accepted}; movb $0x65,4095(%r12); movb $0x71,8191(%r12)
    ${at(4106)}; ${accepted}; ${at(4097)}; ${accepted}; movzbl 8191(%r12),%ebx; cmp $0x71,%ebx; jne fail
    ${at(1)}; ${accepted}; movzbl 4095(%r12),%ebx; cmp $0x65,%ebx; jne fail
    ${at(65537)}; ${accepted}; movzbl 8191(%r12),%ebx; test %ebx,%ebx; jne fail
    movzbl 4095(%r12),%ebx; cmp $0x65,%ebx; jne fail; mov %r12,%rdi; ${sys}; ${accepted}`));
  assert.equal((await compare(f)).status,37);
});

const observed=async (elf,bindings)=> (await WebAssembly.instantiate(observeGlobals(translate(elf).bytes,bindings),
  {io:{write(){assert.fail("unexpected I/O");}}})).instance.exports;
test("revoked/partial operands fault on Linux and Sods; no prefix is committed by Sods",async()=>{
  const f=assemble(finish(`${at(8192)}; ${accepted}; movl $0x12345678,4092(%r12);
    ${at(4096)}; ${accepted}; movabs $0x7766554433221100,%r8; movq %r8,4092(%r12); mov $1,%r14d`));
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV");
  const e=await observed(f.elf,[["base",12],["past",14]]);
  assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.past.value,0n);
  assert.equal(guestBytes(e,e.base.value+4092n,4).readUInt32LE(),0x12345678);
});

test("REP and write see the same page bound; a larger heap is visible to the next write",async()=>{
  const f=assemble(finish(`${at(1)}; ${accepted}; lea 4094(%r12),%rdi; mov $2,%ecx; mov $65,%eax; cld; rep stosb
    mov $1,%edi; lea 4094(%r12),%rsi; mov $2,%edx; mov $1,%eax; syscall; cmp $2,%eax; jne fail
    mov $1,%edi; lea 4094(%r12),%rsi; mov $3,%edx; mov $1,%eax; syscall; cmp $-14,%rax; jne fail
    ${at(65537)}; ${accepted}; movb $66,65536(%r12); mov $1,%edi; lea 65536(%r12),%rsi; mov $1,%edx; mov $1,%eax; syscall; cmp $1,%eax; jne fail`));
  const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.status,37);assert.equal(native.stdout.toString(),"AAB");
  const image=translate(f.elf), writes=[];
  const status=await run(image,(fd,bytes)=>{assert.equal(fd,1);
    writes.push(Buffer.from(bytes));return bytes.length;});
  assert.equal(status,37);assert.deepEqual(Buffer.concat(writes),native.stdout);
});

const loads=(text=0x401000,data=0x402000)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
  SECTIONS { . = ${text}; .text : { *(.text) } :t . = ${data}; .data : { *(.data) } :d }`;
test("future constant heap addresses are checked at runtime, after growth and after revocation",async()=>{
  const fixed=0x403000n;
  for(const action of ["none","grow","revoke"]) {
    const f=assemble(guest(`${begin}; movabs $${fixed},%r13; cmp %r13,%r12; jne fail
      ${action==="none"?"":at(1)+"; "+accepted}
      ${action==="revoke"?"; "+at(0)+"; "+accepted:""}
      movb $37,0x403000; movzbl heapaddr(%rip),%edi; mov $1,%r14d; ${halt}; ud2
      ${fail}; .set heapaddr,0x403000`,'.data\n.byte 0'),loads());
    const e=await observed(f.elf,[["after",14]]);
    if(action==="grow") {assert.equal(startWitness(e,1,0,1),37);assert.equal(e.after.value,1n);}
    else {assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);}
  }
});

test("processes of one compiled module have independent heaps",async()=>{
  const f=assemble(guest(`${begin}; test %eax,%eax; je never; mov $0,%r14d
    ${at(1)}; ${accepted}
    movzbl (%r12),%r14d; test %r14d,%r14d; jne fail; movb $73,(%r12); ${ok}; ud2
    never: call *%rax; ${fail}`,'.data\n.byte 0'),loads());
  const compiled=new WebAssembly.Module(translate(f.elf).bytes), io={io:{write(){assert.fail("unexpected I/O");}}};
  const [a,b]=await Promise.all([WebAssembly.instantiate(compiled,io),WebAssembly.instantiate(compiled,io)]);
  const base=0x403000n;
  assert.equal(startWitness(a.exports,1,0,1),37);
  assert.notEqual(a.exports.address(base,1n,4),-1);assert.equal(a.exports.address(base,1n,1),-1); // NX
  assert.equal(b.exports.address(base,1n,4),-1);
  assert.equal(startWitness(b.exports,1,0,1),37);
});

test("indirect CALL into written heap code is a fetch fault, never a request to translate it",async()=>{
  const f=assemble(finish(`${at(1)}; ${accepted}; movb $0xc3,(%r12); call *%r12; mov $1,%r14d`));
  const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.signal,"SIGSEGV");
  const e=await observed(f.elf,[["after",14]]);assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.after.value,0n); // A cold miss would have returned the raw handoff status, not trapped.
});
