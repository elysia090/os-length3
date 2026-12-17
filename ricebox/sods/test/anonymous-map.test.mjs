import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {limitedMemory,observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const P=4096,U=65536,C=16<<20, A=0x7fffffc00000n-4096n-BigInt(C);
const ok="mov $37,%edi; "+halt, fail="fail: mov $91,%edi; "+halt;
const mmap=(length,options={})=>`movabs $${options.hint??0},%rdi; movabs $${length},%rsi;
  mov $${options.prot??3},%edx; mov $${options.flags??0x22},%r10d; mov $${options.fd??-1},%r8;
  mov $${options.offset??0},%r9; mov $9,%eax; syscall`;
const query="mov $0,%edi; mov $12,%eax; syscall; mov %rax,%r12";
const grow=n=>`lea ${n}(%r12),%rdi; mov $12,%eax; syscall; cmp %rax,%rdi; jne fail`;
const guard=n=>`mov %r12,%rdi; mov $${n},%esi; mov $0,%edx; mov $0x32,%r10d;
  mov $-1,%r8; mov $0,%r9d; mov $9,%eax; syscall; cmp %rdi,%rax; jne fail`;
const put=(fd,addr,length)=>`mov $${fd},%edi; lea ${addr},%rsi; mov $${length},%edx; mov $1,%eax; syscall`;
const marker=put(1,"note(%rip)",1);
const fixture=(body,data='.data\nnote: .byte 65',ld)=>assemble(guest(
  `cmp %eax,%eax; jne nocall; ${body}; ${ok}; ud2; ${fail}; ud2; nocall: call *%rax`,data),ld);
const raw=async(bytes,imports={io:{write(){assert.fail("unexpected transport");}}})=>
  (await WebAssembly.instantiate(bytes,imports)).instance.exports;
const native=f=>{const r=spawnSync(f.file,[],{timeout:1000});assert.ifError(r.error);return r;};

test("private anonymous mmap has fresh page-rounded RW storage, ignores fd, and feeds real I/O",async()=>{
  const f=fixture(`${mmap(1,{fd:333})}; mov %rax,%r12; movzbl 4095(%r12),%edi; test %edi,%edi; jne fail
    movb $65,(%r12); movb $66,4095(%r12); ${mmap(4097)}; mov %rax,%r13
    movzbl 8191(%r13),%edi; test %edi,%edi; jne fail; movb $67,8191(%r13)
    ${put(1,"(%r12)",1)}; ${put(1,"4095(%r12)",1)}; ${put(2,"8191(%r13)",1)}`);
  const r=await compare(f);assert.equal(r.status,37);
  assert.equal(Buffer.concat(r.output[0]).toString(),"AB");assert.equal(Buffer.concat(r.output[1]).toString(),"C");
});

test("sharing a translated image never shares arena contents, and an admitted span is exactly RW, never executable",async()=>{
  const f=fixture(`${mmap(1)}; mov %rax,%r12; movzbl (%r12),%edi; test %edi,%edi; jne fail; movb $73,(%r12)`);
  const mod=new WebAssembly.Module(translate(f.elf).bytes),imports={io:{write(){assert.fail();}}};
  const [a,b]=await Promise.all([WebAssembly.instantiate(mod,imports),WebAssembly.instantiate(mod,imports)]);
  const before=b.exports.memory.buffer.byteLength;
  assert.equal(startWitness(a.exports,1,0,1),37);assert.equal(a.exports.memory.buffer.byteLength,before+U);
  for(const [address,count,perm,admit] of [[A,4096n,6,true],[A+4095n,1n,2,true],[A+4095n,2n,2,false],
    [A-1n,1n,4,false],[A+4096n,1n,4,false],[A,1n,1,false]]) {
    assert.equal(a.exports.address(address,count,perm)!==-1,admit);assert.equal(b.exports.address(address,count,perm),-1);
  }
  assert.equal(b.exports.memory.buffer.byteLength,before);assert.equal(startWitness(b.exports,1,0,1),37);
});

test("growth fits existing capacity, then alternately relocates only the blocked arena; old data and guard survive",async()=>{
  const f=fixture(`${query}; ${grow(1)}; movb $72,(%r12); ${marker}
    ${mmap(4096)}; mov %rax,%r13; movb $65,(%r13); ${marker}
    ${grow(U)}; ${mmap(P)}; ${marker}
    ${grow(U+1)}; ${marker}
    ${mmap(U)}; ${marker}
    ${guard(P)}; movb $75,4096(%r12); ${grow(2*U+1)}; ${marker}
    ${mmap(U)}; ${marker}
    ${grow(4*U)}; movzbl 4096(%r12),%ebx; cmp $75,%ebx; jne fail
    movzbl (%r13),%ebx; cmp $65,%ebx; jne fail; ${marker}`);
  let e;const rows=[],buffers=[];
  const bin=observeGlobals(translate(f.elf).bytes,[["h",12]]);
  e=await raw(bin,{io:{write(fd,offset,n){
    assert.equal(fd,1);assert.equal(n,1);assert.equal(new Uint8Array(e.memory.buffer)[offset],65);
    rows.push([e.memory.buffer.byteLength,e.address(e.h.value+4096n,1n,4),e.address(A,1n,2),e.address(e.h.value,1n,2)]);
    buffers.push(e.memory.buffer);return n;
  }}});
  const initial=e.memory.buffer.byteLength;assert.equal(startWitness(e,1,0,1),37);
  const arenaBase=off=>off<0?-1:(off-initial)/U;
  assert.deepEqual(rows.map(([size])=>(size-initial)/U),[1,2,2,4,6,10,14,14]);
  assert.deepEqual(rows.map(([,h,a,h0])=>[arenaBase(h<0?h0:h-4096),arenaBase(a)]),
    [[0,-1],[0,1],[0,1],[2,1],[2,4],[6,4],[6,10],[6,10]]);
  assert.deepEqual(rows.map(x=>x[3]===-1),[false,false,false,false,false,true,true,true]);
  assert.equal(buffers[1],buffers[2]);assert.equal(buffers[6],buffers[7]); // no grow(0), no stale view
});

test("blocked growth refusal preserves both arena bases/data, and a later request within spare capacity still works",async()=>{
  const f=fixture(`${query}; ${grow(1)}; movb $91,(%r12); ${mmap(P)}; mov %rax,%r13; movb $73,(%r13)
    ${marker}; lea ${U+1}(%r12),%rdi; mov $12,%eax; syscall; lea 1(%r12),%r14; cmp %r14,%rax; jne fail
    ${mmap(U)}; cmp $-12,%rax; jne fail; ${marker}
    ${grow(4097)}; ${mmap(1)}; lea 4096(%r13),%r14; cmp %r14,%rax; jne fail
    movzbl (%r12),%ebx; cmp $91,%ebx; jne fail; movzbl (%r13),%ebx; cmp $73,%ebx; jne fail; ${marker}`);
  const bin=limitedMemory(observeGlobals(translate(f.elf).bytes,[["h",12]]),2);let e;const rows=[];
  e=await raw(bin,{io:{write(_fd,_off,n){rows.push([e.memory.buffer,e.address(e.h.value,1n,6),e.address(A,1n,6),
    e.address(e.h.value+4096n,1n,6),e.address(A+4096n,1n,6)]);return n;}}});
  assert.equal(startWitness(e,1,0,1),37);assert.equal(rows.length,3);
  assert.deepEqual(rows[0],rows[1]);assert.equal(rows[1][3],-1);assert.equal(rows[1][4],-1);
  assert.equal(rows[0][0],rows[2][0]);assert.ok(rows[2][3]>=0&&rows[2][4]>=0);
});

test("zero, overflow, exact capacity and one byte beyond it have unambiguous return values with no partial publication",async()=>{
  const f=fixture(`${mmap(0)}; cmp $-22,%rax; jne fail; ${mmap("0xffffffffffffffff")}; cmp $-12,%rax; jne fail
    ${mmap(C+1)}; cmp $-12,%rax; jne fail; ${mmap(C)}; mov %rax,%r12; movb $73,${C-1}(%r12)
    ${mmap(1)}; cmp $-12,%rax; jne fail; movzbl ${C-1}(%r12),%ebx; cmp $73,%ebx; jne fail`);
  const e=await raw(translate(f.elf).bytes),before=e.memory.buffer.byteLength;
  assert.equal(startWitness(e,1,0,1),37);assert.equal(e.memory.buffer.byteLength,before+C);
  assert.equal(e.address(A+BigInt(C),1n,4),-1);
});

test("unsupported hints, offsets, protections and file/shared maps never become private RW success",async()=>{
  for(const opts of [{hint:0x500000},{offset:4096},{prot:7},{flags:0x21},{flags:2}]) {
    const f=fixture(`${mmap(7)}; movb $65,(%rax); ${mmap(1,opts)}; mov $71,%r14d`);
    const e=await raw(observeGlobals(translate(f.elf).bytes,[["after",14]])),before=e.memory.buffer.byteLength;
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.after.value,0n);assert.equal(e.memory.buffer.byteLength,before+U);
    assert.equal(new Uint8Array(e.memory.buffer)[e.address(A,1n,4)],65);assert.equal(e.address(A+4096n,1n,4),-1);
  }
});

test("coalesced anonymous pages obey forward and reverse REP limits; the byte outside the window is never exposed",async()=>{
  const f=fixture(`${mmap(1)}; mov %rax,%r12; ${mmap(1)}; lea 4096(%r12),%r14; cmp %rax,%r14; jne fail
    lea 4095(%r12),%rdi; mov $0x91,%eax; mov $3,%ecx; cld; rep stosb; ${put(1,"4095(%r12)",3)}
    lea 1(%r12),%rdi; mov $0xd2,%eax; mov $4,%ecx; std; rep stosb; mov $97,%r14d`);
  const seen=[];let e;e=await raw(observeGlobals(translate(f.elf).bytes,[["h",12],["left",1],["cursor",7],["flags",16]]),
    {io:{write(_fd,off,n){seen.push(...new Uint8Array(e.memory.buffer,off,n));return n;}}});
  assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.deepEqual(seen,[0x91,0x91,0x91]);assert.equal(e.cursor.value,A-1n);assert.equal(e.left.value,2n);
  assert.equal(e.flags.value&0x400n,0x400n);const off=e.address(A,3n,4);
  assert.deepEqual([...new Uint8Array(e.memory.buffer,off,3)],[0xd2,0xd2,0]);assert.equal(e.address(A-1n,1n,4),-1);
});

test("constant RIP-relative accesses see the anonymous window only after allocation; a high ELF chooses a different window",async()=>{
  const ld=(text,target)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x${text.toString(16)}; .text : { *(.text) } :t
      . = ALIGN(4096); .data : { *(.data) } :d wanted = 0x${target.toString(16)}; }`;
  for(const mapped of [false,true]){
    const f=fixture(`${mapped?mmap(1):"nop"}; movb $39,wanted(%rip); movzbl wanted(%rip),%ebx; cmp $39,%ebx; jne fail`,
      '.data\n.byte 0',ld(A-(32n<<20n),A)),e=await raw(translate(f.elf).bytes);
    if(mapped)assert.equal(startWitness(e,1,0,1),37);
    else assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  }
  const alt=0x100000000n, f=fixture(`${mmap(4096)}; movabs $0x100000000,%rcx; cmp %rcx,%rax; jne fail
    movb $73,(%rax); movzbl (%rax),%ebx; cmp $73,%ebx; jne fail`,'.data\n.byte 0',ld(A,alt));
  const e=await raw(translate(f.elf).bytes);assert.equal(startWitness(e,1,0,1),37);
  assert.notEqual(e.address(A,1n,1),-1);assert.equal(e.address(alt,1n,1),-1); // own RX image, private RW mapping
});

test("unmodified cold code and host I/O see the two relocated arenas, never their old physical offsets",async()=>{
  const f=assemble(guest(`${query}; ${grow(1)}; ${mmap(1)}; mov %rax,%r13
    movb $72,(%r12); movb $65,(%r13); mov $67,%r14d; call *target(%rip); ${put(1,"1(%r13)",1)}
    ${grow(U+1)}; ${mmap(U)}; movb $73,(%r12); movb $74,(%r13); mov $68,%r14d
    call *target(%rip); ${put(1,"1(%r13)",1)}; ${ok}; ud2; ${fail}; ud2
    late: ${put(1,"(%r12)",1)}; ${put(1,"(%r13)",1)}; mov %r14b,1(%r13); ret`,'.data\ntarget: .quad late'));
  const n=native(f);assert.equal(n.status,37);assert.equal(n.stdout.toString(),"HACIJD");
  const img=translate(f.elf),out=[];
  assert.equal(await run(img,(fd,bytes)=>{assert.equal(fd,1);out.push(Buffer.from(bytes));return bytes.length;}),37);
  assert.deepEqual(Buffer.concat(out),n.stdout);assert.equal(img.work.compiled,1);assert.equal(img.work.links,1);
});

test("a private RW anonymous page is not an executable cold-translation target",async()=>{
  const f=fixture(`${mmap(1)}; movb $0xc3,(%rax); call *%rax; mov $73,%r14d`);
  assert.equal(native(f).signal,"SIGSEGV");
  const e=await raw(observeGlobals(translate(f.elf).bytes,[["after",14]]));assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.after.value,0n);assert.equal(e.address(A,1n,1),-1);
});

test("the final blocked reservation clips doubling at 16 MiB and copies only live heap data after shrink",async()=>{
  const nine=9<<20,f=fixture(`${query}; ${grow(nine)}; movb $72,(%r12); movb $83,4096(%r12);
    ${grow(1)}; ${mmap(1)}; movb $65,(%rax); ${marker};
    ${grow(nine+1)}; movzbl (%r12),%ebx; cmp $72,%ebx; jne fail;
    movzbl 4096(%r12),%ebx; test %ebx,%ebx; jne fail; ${marker};
    ${grow(C)}; movb $71,${C-1}(%r12); ${marker}`);
  const sizes=[];let e;e=await raw(translate(f.elf).bytes,{io:{write(_fd,_off,n){sizes.push(e.memory.buffer.byteLength);return n;}}});
  const initial=e.memory.buffer.byteLength;assert.equal(startWitness(e,1,0,1),37);
  assert.deepEqual(sizes.map(s=>s-initial),[nine+U,nine+U+C,nine+U+C]);
  assert.equal(new Uint8Array(e.memory.buffer)[e.address(A,1n,4)],65);
});

test("one compiled cold RIP-relative load/store follows both live bases through two relocations",async()=>{
  // The fixed addresses are part of this Sods layout; Linux chooses other mmap/brk VAs.
  const ld=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x${(A-(32n<<20n)).toString(16)}; .text : { *(.text) } :t
      . = ALIGN(4096); .data : { *(.data) } :d heap0 = ALIGN(4096); anon0 = 0x${A.toString(16)}; }`;
  const sample=(av,hv,aw,hw)=>`movb $${av},(%r13); movb $${hv},(%r12); mov $${aw},%r14d; mov $${hw},%r15d
    call *target(%rip); ${put(1,"1(%r13)",2)}; ${put(1,"1(%r12)",2)}`;
  const f=assemble(guest(`${query}; ${grow(1)}; ${mmap(1)}; mov %rax,%r13;
    ${sample(65,72,67,68)}; ${grow(U+1)}; ${mmap(U)}; ${sample(73,74,75,76)}
    ${grow(2*U+1)}; ${mmap(U)}; ${sample(77,78,79,80)}; ${ok}; ud2; ${fail}; ud2
    late: movzbl anon0(%rip),%ebx; mov %bl,2(%r13); mov %r14b,anon0+1(%rip)
      movzbl heap0(%rip),%ebx; mov %bl,2(%r12); mov %r15b,heap0+1(%rip); ret`,'.data\ntarget: .quad late'),ld);
  const img=translate(f.elf),out=[];
  assert.equal(await run(img,(fd,bytes)=>{assert.equal(fd,1);out.push(Buffer.from(bytes));return bytes.length;}),37);
  assert.equal(Buffer.concat(out).toString(),"CADHKILJOMPN");
  assert.equal(img.work.units,1);assert.equal(img.work.compiled,1);assert.equal(img.work.links,1);
});
