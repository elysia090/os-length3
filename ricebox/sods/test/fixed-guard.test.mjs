import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const P=4096, check="cmp %rdi,%rax; jne fail";
const brk="mov $12,%eax; syscall", query="xor %edi,%edi; "+brk;
const size=n=>`lea ${n}(%r12),%rdi; ${brk}; ${check}`;
const guard=(delta,len,opts={})=>`lea ${delta}(%r12),%rdi; movabs $${len},%rsi; mov $${opts.prot??0},%edx;
  mov $${opts.flags??0x32},%r10d; mov $-1,%r8; mov $${opts.offset??0},%r9; mov $9,%eax; syscall`;
const write=(d,len)=>`mov $1,%edi; lea ${d}(%r12),%rsi; mov $${len},%edx; mov $1,%eax; syscall`;
const source=body=>guest(`${query}; mov %rax,%r12; ${body}; mov $37,%edi; ${halt}
  ud2; fail: mov $99,%edi; ${halt}`);
const map=(d,n)=>guard(d,n)+"; "+check;
const expect=(r)=>`cmp $${r},%rax; jne fail`;
// A statically reachable but untaken indirect edge exports the same process
// ADDRESS helper used by generated instructions. Inspect only admitted bases.
const fixture=(body,inspect=false)=>assemble(source((inspect?
  "xor %eax,%eax; test %eax,%eax; je .Lbody; call *%rax; .Lbody: ":"")+body));

test("a subpage request replaces the full live page, leaving break and both neighboring values intact",async()=>{
  const f=fixture(`${size(3*P)}; movb $65,4095(%r12); movb $67,4096(%r12); movb $66,8192(%r12)
    ${map(P,1)}; ${map(P,P)}; ${query}; lea 12288(%r12),%r14; cmp %r14,%rax; jne fail
    ${write(P-1,1)}; ${expect(1)}; ${write(P,1)}; ${expect(-14)};
    ${write(2*P-1,1)}; ${expect(-14)}; ${write(2*P,1)}; ${expect(1)}`);
  const r=await compare(f);assert.equal(r.status,37);assert.equal(Buffer.concat(r.output[0]).toString(),"AB");
});

test("shrinking within a page retains its guard; page shrink removes only the suffix and regrowth is zero",async()=>{
  const f=fixture(`${size(4*P)}; movb $67,4095(%r12); movb $81,4096(%r12); movb $82,8192(%r12)
    ${map(P,2*P)}; ${size(P+99)}; ${size(P+1)}; ${write(P+50,1)}; ${expect(-14)}
    ${size(4*P)}; ${write(P,1)}; ${expect(-14)}
    movzbl 8192(%r12),%ebx; test %ebx,%ebx; jne fail; movb $83,8192(%r12)
    ${size(P)}; ${size(3*P)}; movzbl 4096(%r12),%ebx; test %ebx,%ebx; jne fail
    movzbl 8192(%r12),%ebx; test %ebx,%ebx; jne fail; ${write(P-1,1)}; ${expect(1)}`);
  const r=await compare(f);assert.equal(r.status,37);assert.equal(Buffer.concat(r.output[0]).toString(),"C");
});

async function fault(body,bindings=[]) {
  const f=fixture(body,true), native=spawnSync(f.file,[],{timeout:1000});
  assert.ifError(native.error);assert.equal(native.signal,"SIGSEGV");
  const m=observeGlobals(translate(f.elf).bytes,[["base",12],["after",14],...bindings]);
  const {instance:{exports:e}}=await WebAssembly.instantiate(m,{io:{write(){assert.fail("bad range was transported");}}});
  assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);
  return e;
}

test("a scalar read in a guard and a word store straddling it fault before any result or partial write",async()=>{
  for (const op of ["movq 4096(%r12),%r14","movq %rax,4092(%r12)"]) {
    const e=await fault(`${size(3*P)}; movl $0x12345678,4092(%r12); ${map(P,P)};
      movabs $0x7766554433221100,%rax; ${op}; mov $1,%r14d`);
    assert.equal(new DataView(e.memory.buffer).getUint32(e.address(e.base.value,1n,4)+P-4,true),0x12345678);
  }
});

test("REP STOS stops at the first inaccessible byte in either direction, with exactly three stores retired",async()=>{
  for(const backward of [false,true]) {
    const start=backward?2*P+2:P-3;
    const e=await fault(`${size(3*P)}; ${map(P,P)}; lea ${start}(%r12),%rdi;
      mov $7,%ecx; mov $90,%eax; ${backward?"std":"cld"}; rep stosb; mov $1,%r14d`,[["count",1],["cursor",7]]);
    assert.equal(e.count.value,4n);assert.equal(e.cursor.value-e.base.value,BigInt(backward?2*P-1:P));
    const offset=e.address(e.base.value,1n,4);assert.notEqual(offset,-1);
    const pages=new Uint8Array(e.memory.buffer,offset,3*P);
    const expected=new Uint8Array(3*P);expected.fill(90,backward?2*P:P-3,backward?2*P+3:P);assert.deepEqual(pages,expected);
  }
});

test("adjacent and overlapping guards coalesce; disjoint, empty, misaligned, overflow or nonheap requests cannot alter them",async()=>{
  const f=fixture(`${size(6*P)}; movb $91,(%r12); movb $92,20480(%r12)
    ${map(2*P,P)}; ${map(P,P)}; ${map(2*P,P+1)}; ${map(P,2*P)}
    ${guard(5*P,P)}; ${expect(-12)}; ${guard(0,0)}; ${expect(-22)}; ${guard(1,1)}; ${expect(-22)}
    ${guard(0,1,{offset:1})}; ${expect(-22)}; ${guard(0,"-1")}; ${expect(-12)}; ${guard(-P,P)}; ${expect(-12)}
    ${guard(6*P,1)}; ${expect(-12)}; ${write(P,1)}; ${expect(-14)}; ${write(4*P-1,1)}; ${expect(-14)}
    movzbl (%r12),%r8d; cmp $91,%r8d; jne fail; movzbl 20480(%r12),%r8d; cmp $92,%r8d; jne fail`);
  // A second disjoint guard or replacement of other mappings is legal on Linux;
  // this explicitly bounded model declines it without touching prior mappings.
  const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
    {io:{write(){assert.fail("inaccessible range escaped");}}});
  assert.equal(startWitness(e,1,0,1),37);
});

test("unsupported file-backed/nonfixed guard, nonzero aligned offset and fixed non-NONE modes do not silently succeed",async()=>{
  for(const opts of [{flags:0x12},{flags:0x22},{offset:P},{prot:3}]) {
    const f=fixture(`${size(2*P)}; movb $77,(%r12); ${guard(0,P,opts)}; mov $1,%r14d`,true);
    const {instance:{exports:e}}=await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,[["after",14],["base",12]]),
      {io:{write(){assert.fail();}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);
    assert.equal(new Uint8Array(e.memory.buffer,e.address(e.base.value,1n,4),1)[0],77);
  }
});


test("misaligned REP STOSD retires only complete words before the guard in either direction",async()=>{
  for(const back of [false,true]) {
    const start=back?2*P+5:P-10, next=back?2*P-3:P-2;
    const e=await fault(`${size(3*P)}; ${map(P,P)}; lea ${start}(%r12),%rdi;
      mov $6,%ecx; mov $0x87654321,%eax; ${back?"std":"cld"}; rep stosl; mov $1,%r14d`,
      [["count",1],["cursor",7],["flags",16]]);
    assert.equal(e.count.value,4n);assert.equal(e.cursor.value-e.base.value,BigInt(next));
    assert.equal(e.flags.value&0x400n,back?0x400n:0n);
    const offset=e.address(e.base.value,1n,4);assert.notEqual(offset,-1);
    const expected=Buffer.alloc(3*P);expected.writeUInt32LE(0x87654321,start);
    expected.writeUInt32LE(0x87654321,start+(back?-4:4));
    assert.deepEqual(Buffer.from(e.memory.buffer,offset,3*P),expected);
  }
});
