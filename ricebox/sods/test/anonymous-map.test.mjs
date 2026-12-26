import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const P=4096,U=65536, A=0x70000000n;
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
  assert.equal(startWitness(a.exports,1,0,1),37);
  for(const [address,count,perm,admit] of [[A,4096n,6,true],[A+4095n,1n,2,true],[A+4095n,2n,2,false],
    [A-1n,1n,4,false],[A+4096n,1n,4,false],[A,1n,1,false]]) {
    assert.equal(a.exports.address(address,count,perm)!==-1,admit);assert.equal(b.exports.address(address,count,perm),-1);
  }
  assert.equal(startWitness(b.exports,1,0,1),37);
});

test("zero and overflowing lengths return their errors",async()=>{
  const f=fixture(`${mmap(0)}; cmp $-22,%rax; jne fail; ${mmap("0xffffffffffffffff")}; cmp $-12,%rax; jne fail`);
  assert.equal((await compare(f)).status,37);
});

test("a hint, an offset, an executable protection, a sole sharer and flags without an effect are accepted; others stop",async()=>{
  for(const opts of [{hint:0x500000},{offset:4096},{prot:7},{flags:0x21},{flags:0x3d822},{flags:0x1d821}])
    assert.equal((await compare(fixture(`${mmap(1,opts)}; movb $65,(%rax); movzbl (%rax),%ebx; cmp $65,%ebx; jne fail`))).status,37);
  for(const flags of [0x62,0x122,0x2022,0x40022])await assert.rejects(run(translate(fixture(mmap(1,{flags})).elf),()=>assert.fail()),WebAssembly.RuntimeError);
});

test("a no-replace mapping takes free pages at its address and leaves used ones alone",async()=>{
  const at=(hint,flags)=>mmap(8192,{hint,flags}),want=n=>`mov $${n},%rcx; cmp %rcx,%rax; jne fail`;
  const f=fixture(`${at(0x50000000,0x100022)}; ${want(0x50000000)}; movb $65,4096(%rax)
    ${at(0x50001000,0x100022)}; ${want(-17)}; ${at(0x4ffff000,0x100032)}; ${want(-17)}; ${at(0x50002000,0x100021)}; ${want(0x50002000)}
    ${at(0x50000001,0x100022)}; ${want(-22)}; ${mmap(1,{flags:0x20})}; ${want(-22)}; ${mmap(1,{flags:0x23})}; ${want(-22)}
    cmpb $65,0x50001000; jne fail; cmpb $0,0x50003fff; jne fail`);
  assert.equal((await compare(f)).status,37);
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

test("constant RIP-relative accesses see the anonymous window only after allocation; an image at that address moves it",async()=>{
  const ld=(text,target)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x${text.toString(16)}; .text : { *(.text) } :t
      . = ALIGN(4096); .data : { *(.data) } :d wanted = 0x${target.toString(16)}; }`;
  for(const mapped of [false,true]){
    const f=fixture(`${mapped?mmap(1):"nop"}; movb $39,wanted(%rip); movzbl wanted(%rip),%ebx; cmp $39,%ebx; jne fail`,
      '.data\n.byte 0',ld(A-(32n<<20n),A)),e=await raw(translate(f.elf).bytes);
    if(mapped)assert.equal(startWitness(e,1,0,1),37);
    else assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  }
  const f=fixture(`${mmap(4096)}; movb $73,(%rax); movzbl (%rax),%ebx; cmp $73,%ebx; jne fail`,'.data\n.byte 0',ld(A,A+(1n<<32n)));
  const e=await raw(translate(f.elf).bytes);assert.equal(startWitness(e,1,0,1),37);
  assert.notEqual(e.address(A,1n,1),-1); // the image still owns the address a mapping would have used
});

test("translated code and host I/O see the two relocated arenas, never their old physical offsets",async()=>{
  const f=assemble(guest(`${query}; ${grow(1)}; ${mmap(1)}; mov %rax,%r13
    mov $4000,%ebp; warm: call *spin(%rip); dec %ebp; jnz warm
    movb $72,(%r12); movb $65,(%r13); mov $67,%r14d; call *target(%rip); ${put(1,"1(%r13)",1)}
    ${grow(U+1)}; ${mmap(U)}; movb $73,(%r12); movb $74,(%r13); mov $68,%r14d
    call *target(%rip); ${put(1,"1(%r13)",1)}; ${ok}; ud2; ${fail}; ud2
    late: ${put(1,"(%r12)",1)}; ${put(1,"(%r13)",1)}
    body: mov %r14b,1(%r13); ret`,'.data\ntarget: .quad late\nspin: .quad body'));
  const n=native(f);assert.equal(n.status,37);assert.equal(n.stdout.toString(),"HACIJD");
  const img=translate(f.elf),out=[];
  assert.equal(await run(img,(fd,bytes)=>{assert.equal(fd,1);out.push(Buffer.from(bytes));return bytes.length;}),37);
  assert.deepEqual(Buffer.concat(out),n.stdout);assert.ok(img.work.compiled>0);
});

test("a private RW anonymous page is not an executable cold-translation target",async()=>{
  const f=fixture(`${mmap(1)}; movb $0xc3,(%rax); call *%rax; mov $73,%r14d`);
  assert.equal(native(f).signal,"SIGSEGV");
  const e=await raw(observeGlobals(translate(f.elf).bytes,[["after",14]]));assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  assert.equal(e.after.value,0n);assert.equal(e.address(A,1n,1),-1);
});

test("a RIP-relative load and store reach the heap and a mapping as both grow",async()=>{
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
});
