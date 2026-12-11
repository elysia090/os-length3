import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";
const exit37="mov $37,%edi; "+halt;
const baselineRAX=0x7d665544be12c3f0n, baselineMem=0x428756341cda2755n;
const source=0x83f2176e598ac1b9n;

function subFlags(a,b,bits) {
  const sign=1n<<BigInt(bits-1), r=BigInt.asUintN(bits,a-b);
  const parity=(Number(r&255n).toString(2).split("1").length-1)%2===0;
  return BigInt(Number(a<b) | (parity?4:0) | Number((a^b^r)&16n) |
    (r===0n?64:0) | ((r&sign)?128:0) | (((a^b)&(a^r)&sign)?2048:0));
}

for(const locked of [false,true]) test((locked?"LOCK ":"")+"CMPXCHG: both outcomes, all widths and subtraction flags",async()=>{
  const rows=[], lines=[];
  for(const [bits,reg,op] of [[8,"%r12b","b"],[16,"%r12w","w"],[32,"%r12d","l"],[64,"%r12","q"]]) {
    const mask=(1n<<BigInt(bits))-1n, sign=1n<<BigInt(bits-1);
    for(const [a,b] of [[0n,0n],[sign,sign],[0n,1n],[sign,1n],[sign-1n,mask],[0x10n,0xfn]]) {
      const oldRAX=(baselineRAX&~mask)|a, oldMem=(baselineMem&~mask)|b, yes=a===b;
      const rax=yes ? oldRAX : bits===32 ? b : (oldRAX&~mask)|b;
      const mem=yes ? (oldMem&~mask)|(source&mask) : oldMem;
      const df=rows.length%2===1, at=rows.length*32;
      rows.push([rax,mem,subFlags(a,b,bits)|(df?1024n:0n),source]);
      lines.push(`movabs $0x${oldMem.toString(16)},%r13; mov %r13,cell(%rip)
        movabs $0x${oldRAX.toString(16)},%rax; movabs $0x${source.toString(16)},%r12
        lea cell-3(%rip),%r8; mov $2,%r9d; ${df?"std":"cld"}
        ${locked?"lock ":""}cmpxchg${op} ${reg},${df?"-1(%r8,%r9,2)":"cell(%rip)"}
        mov %rax,out+${at}(%rip); mov cell(%rip),%r13; mov %r13,out+${at+8}(%rip)
        mov %r12,out+${at+24}(%rip); mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
        and $0xcd5,%r11d; mov %r11,out+${at+16}(%rip)`);
    }
  }
  const size=rows.length*32; lines.push(`cld; mov $1,%edi; lea out(%rip),%rsi; mov $${size},%edx; mov $1,%eax; syscall; ${exit37}`);
  const f=assemble(guest(lines.join("\n"),`.data\n.p2align 4\ncell: .quad 0\nout: .skip ${size}`));
  const result=await compare(f);assert.equal(result.status,37);const bytes=Buffer.concat(result.output[0]);
  for(const [i,row] of rows.entries())assert.deepEqual(row.map((_,j)=>bytes.readBigUInt64LE(32*i+8*j)),row,"case "+i);
});

test("AH can supply the new byte; an address based on the old accumulator is resolved before failure",async()=>{
  const f=assemble(guest(`mov $0xab21,%eax; lock cmpxchgb %ah,small(%rip); jne bad
    movzbl small(%rip),%r8d; cmp $0xab,%r8d; jne bad
    lea wide(%rip),%rax; mov $38,%r8d; lock cmpxchgl %r8d,(%rax); je bad
    cmp $37,%eax; jne bad; mov wide(%rip),%edi; ${halt}
    bad: mov $99,%edi; ${halt}`, ".data\n.p2align 3\nwide: .long 37\nsmall: .byte 0x21"));
  assert.equal((await compare(f)).status,37);
});

test("a read-only or partial operand faults on both equal and unequal comparisons, before changing anything",async()=>{
  for(const [match,ro] of [[true,true],[false,true],[true,false],[false,false]]) {
    const start=ro?0x403ff8:0x403ffc, size=ro?8:4, old=match?0n:7n;
    const ld=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${ro?4:6}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${start}; .data : { *(.data) } :data }`;
    const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; mov $${old},%eax; mov $73,%r12d; lea cell(%rip),%r13
      ${ro?"lock ":""}cmpxchgq %r12,(%r13); mov $37,%r14d; ud2`,`.data\ncell: .zero ${size}`),ld);
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["acc",0],["src",12],["flags",16],["after",14]]),
      {io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual([e.acc.value,e.src.value,e.flags.value&0x8d5n,e.after.value],[old,73n,0x894n,0n]);
    assert.deepEqual(Buffer.from(e.memory.buffer,start-0x401000,size),Buffer.alloc(size));
  }
});

test("a dynamic write-only mapping cannot supply either comparison outcome",async()=>{
  const ld=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(2); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :text . = 0x403000; .data : { *(.data) } :data }`;
  for(const match of [true,false]) {
    const snapshots=[];
    for(const before of [true,false]) {
      const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; std
        mov $${match?17:7},%eax; mov $73,%r12d; lea cell-4(%rip),%r13; mov $2,%r9d
        .byte ${before?"0x0f,0x0b":"0x66,0x90"}; lock cmpxchgq %r12,-4(%r13,%r9,4)
        mov $91,%r14d; ${exit37}`,'.data\n.quad 0x1122334455667788\ncell: .quad 17,0x1a2b3c4d5e6f7081'),ld);
      if(!before) {
        // Linux/x86 admits reads through a writable PTE; Sods honors PF_R separately.
        const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.status,37);
      }
      const regs=Array.from({length:17},(_,i)=>["r"+i,i]);
      const {instance:{exports:e}}=await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,regs),
        {io:{write(){assert.fail("unexpected I/O");}}});
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      snapshots.push([regs.map(([name])=>e[name].value),Buffer.from(new Uint8Array(e.memory.buffer,0x2000,24))]);
    }
    assert.deepEqual(snapshots[1],snapshots[0]); // all GPRs, flags, operand and both neighbors
  }
});

test("unsupported register CMPXCHG and LOCK on unrelated instructions do not retire",async()=>{
  for (const [bytes,expected] of [["0x0f,0xb1,0xd1",37],["0xf0,0x0f,0xb1,0xd1","SIGILL"],["0xf0,0x90","SIGILL"]]) {
    const f=assemble(guest(`mov $17,%eax; mov $17,%ecx; mov $73,%edx
      .byte ${bytes}; ${exit37}`));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal??n.status,expected);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
      {io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  }
});

test("a failed comparison can replace a JMP target, not an unrelated register",async()=>{
  for(const dest of ["%rax","%r9"]) {
    const f=assemble(guest(`lea first(%rip),%rax; lea first(%rip),%r9
      lock cmpxchgq %r8,word(%rip); jmp *${dest}
      first: ${exit37}; ud2; other: mov $73,%edi; ${halt}`,'.data\n.p2align 3\nword: .quad other'));
    if(dest==="%r9") assert.equal((await compare(f)).status,37);
    else {
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,73);
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
        {io:{write(){assert.fail("unexpected I/O");}}});
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError); // no valid static RAX proof
    }
  }
});
