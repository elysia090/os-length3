import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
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
  // This fixture grew exactly one Wasm page; its first 4 KiB remain admitted.
  const heapOffset=e.memory.buffer.byteLength-65536;
  assert.equal(new DataView(e.memory.buffer).getUint32(heapOffset+4092,true),0x12345678);
});

test("REP and write see the same page bound; adapter acquires a fresh view after real Wasm growth",async()=>{
  const f=assemble(finish(`${at(1)}; ${accepted}; lea 4094(%r12),%rdi; mov $2,%ecx; mov $65,%eax; cld; rep stosb
    mov $1,%edi; lea 4094(%r12),%rsi; mov $2,%edx; mov $1,%eax; syscall; cmp $2,%eax; jne fail
    mov $1,%edi; lea 4094(%r12),%rsi; mov $3,%edx; mov $1,%eax; syscall; cmp $-14,%rax; jne fail
    ${at(65537)}; ${accepted}; movb $66,65536(%r12); mov $1,%edi; lea 65536(%r12),%rsi; mov $1,%edx; mov $1,%eax; syscall; cmp $1,%eax; jne fail`));
  const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.status,37);assert.equal(native.stdout.toString(),"AAB");
  const image=translate(f.elf), writes=[];let old;
  const status=await run(image,(fd,bytes)=>{assert.equal(fd,1);
    if(!old) old=bytes;else {assert.notEqual(bytes.buffer,old.buffer);assert.equal(old.byteLength,0);}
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

// Set only the module's engine memory maximum, without altering any code or
// imports. A one-page growth is real; the next one must fail inside memory.grow.
function limitedMemory(bytes) {
  const scan={at:8};const read=()=>{
    let x=0,s=0,b;do {b=bytes[scan.at++];x+=(b&127)*2**s;s+=7;}while(b&128);return x;
  };
  while(scan.at<bytes.length) {
    const start=scan.at, kind=bytes[scan.at++], len=read(), end=scan.at+len;
    if(kind!==5){scan.at=end;continue;}
    assert.equal(read(),1);assert.equal(read(),0);const pages=read();assert.equal(scan.at,end);assert.ok(pages+1<128);
    return Buffer.concat([bytes.subarray(0,start),Buffer.from([5,4,1,1,pages,pages+1]),bytes.subarray(end)]);
  }
  throw new Error("missing process memory");
}
test("backing failure returns the old break and does not publish or erase anything; a smaller retry can succeed",async()=>{
  const f=assemble(finish(`${at(1)}; ${accepted}; movb $91,(%r12);
    ${at(65537)}; lea 1(%r12),%r13; cmp %r13,%rax; jne fail; ${query}; cmp %r13,%rax; jne fail
    mov $1,%edi; lea 4096(%r12),%rsi; mov $1,%edx; mov $1,%eax; syscall; cmp $-14,%rax; jne fail
    ${at(4097)}; ${accepted}; movzbl (%r12),%r9d; cmp $91,%r9d; jne fail; movzbl 4096(%r12),%r9d; test %r9d,%r9d; jne fail`));
  const {instance:{exports:e}}=await WebAssembly.instantiate(limitedMemory(translate(f.elf).bytes),
    {io:{write(){assert.fail("refused bytes must not reach the transport");}}});
  const initial=e.memory.buffer.byteLength;assert.equal(startWitness(e,1,0,1),37);
  assert.equal(e.memory.buffer.byteLength,initial+65536);
});

test("same compiled module, independent processes; past the 16 MiB cap is refused without growing",async()=>{
  const f=assemble(guest(`${begin}; test %eax,%eax; je never; mov $0,%r14d
    ${at(16777217)}; cmp %r12,%rax; jne fail; ${at(1)}; ${accepted}
    movzbl (%r12),%r14d; test %r14d,%r14d; jne fail; movb $73,(%r12); ${ok}; ud2
    never: call *%rax; ${fail}`,'.data\n.byte 0'),loads());
  const compiled=new WebAssembly.Module(translate(f.elf).bytes), io={io:{write(){assert.fail("unexpected I/O");}}};
  const [a,b]=await Promise.all([WebAssembly.instantiate(compiled,io),WebAssembly.instantiate(compiled,io)]);
  const base=0x403000n, before=b.exports.memory.buffer.byteLength;
  assert.equal(startWitness(a.exports,1,0,1),37);assert.equal(a.exports.memory.buffer.byteLength,before+65536);
  assert.notEqual(a.exports.address(base,1n,4),-1);assert.equal(a.exports.address(base,1n,1),-1); // NX
  assert.equal(b.exports.address(base,1n,4),-1);assert.equal(b.exports.memory.buffer.byteLength,before);
  assert.equal(startWitness(b.exports,1,0,1),37);
});

test("stack and four-level user ceilings may leave no room for any heap; no wrap or allocation",async()=>{
  for(const end of [0x7fffffc00000,0x7ffffffff000]) {
    const f=assemble(guest(`${begin}; movabs $${end},%r13; cmp %r13,%r12; jne fail
      ${at(1)}; cmp %r12,%rax; jne fail; movabs $-1,%rdi; ${sys}; cmp %r12,%rax; jne fail; ${ok}; ud2; ${fail}`,
      '.data\n.long 0'),loads(end-0x3000,end-4));
    const e=await observed(f.elf,[]), before=e.memory.buffer.byteLength;
    assert.equal(startWitness(e,1,0,1),37);assert.equal(e.memory.buffer.byteLength,before);
  }
});

test("the exact 16 MiB limit is usable, one byte above leaves the break and last byte intact",async()=>{
  const f=assemble(finish(`${at(1<<24)}; ${accepted}; mov %rax,%r13; movb $65,-1(%r13)
    ${at((1<<24)+1)}; cmp %r13,%rax; jne fail; ${query}; cmp %r13,%rax; jne fail
    movzbl -1(%r13),%r8d; cmp $65,%r8d; jne fail`));
  const e=await observed(f.elf,[]),before=e.memory.buffer.byteLength;
  assert.equal(startWitness(e,1,0,1),37);assert.equal(e.memory.buffer.byteLength,before+(1<<24));
});

test("indirect CALL into written heap code is a fetch fault, never a request to translate it",async()=>{
  const f=assemble(finish(`${at(1)}; ${accepted}; movb $0xc3,(%r12); call *%r12; mov $1,%r14d`));
  const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.signal,"SIGSEGV");
  const e=await observed(f.elf,[["after",14]]);assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.after.value,0n); // A cold miss would have returned the raw handoff status, not trapped.
});
