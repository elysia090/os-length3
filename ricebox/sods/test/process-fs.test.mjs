import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";
import { run } from "../src/index.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37="mov $37,%edi; "+halt;
const setfs="mov $0x1002,%edi; mov $158,%eax; syscall";
const getfs="mov $0x1003,%edi; mov $158,%eax; syscall";
const print=(name,n)=>`mov $1,%edi; lea ${name}(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const words=bytes=>Array.from({length:bytes.length/8},(_,i)=>bytes.readBigUInt64LE(i*8));

test("FS belongs to the process: SET/GET, SIB, FS-relative writes, RIP offsets and LEA",async()=>{
  const f=assemble(guest(`lea answer(%rip),%rsi; ${getfs}
    lea tls(%rip),%rsi; movabs $0x100001002,%rdi; movabs $0x10000009e,%rax; syscall
    mov %rax,answer+8(%rip); lea actual(%rip),%rsi
    movabs $0x100001003,%rdi; mov $158,%eax; syscall
    lea tls(%rip),%r8; sub %r8,actual(%rip); mov actual(%rip),%r8; mov %r8,answer+16(%rip)
    mov %fs:0,%r8; mov %r8,answer+24(%rip)
    movabs $-2,%r13; mov $3,%r12d
    mov %fs:4(%r13,%r12,2),%r8; mov %r8,answer+32(%rip)
    addq $7,%fs:8; mov %fs:8,%r8; mov %r8,answer+40(%rip)
    mov %r8,%fs:16; mov tls+16(%rip),%r8; mov %r8,answer+48(%rip)
    movabs $-8,%r14; mov %fs:0(%r14),%r8; mov %r8,answer+56(%rip)
    .byte 0x64,0x49,0x8d,0x5c,0x24,0x08
    mov %rbx,answer+64(%rip)
    mov $16,%esi; ${setfs}; mov %fs:tls-16(%rip),%r8; mov %r8,answer+72(%rip)
    movabs $-1,%rsi; ${setfs}; mov %rax,answer+80(%rip)
    lea answer+88(%rip),%rsi; ${getfs}
    ${print("answer",96)}; ${exit37}`,
    ".data\n.quad 79\ntls: .quad 11,19,0\nactual: .quad -1\nanswer: .fill 12,8,0x5555"));
  const a=await compare(f); assert.equal(a.status,37);
  assert.deepEqual(words(Buffer.concat(a.output[0])),
    [0n,0n,0n,11n,19n,26n,26n,79n,11n,11n,0xffffffffffffffffn,16n]);
});

test("GET_FS writes one whole unsigned long or returns EFAULT without changing its source or destination",async()=>{
  const layout=flags=>`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); args PT_LOAD FLAGS(6); dst PT_LOAD FLAGS(${flags}); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :text . = 0x402000; .data : { *(.data) } :args
      . = 0x403ffc; .dst : { *(.dst) } :dst }`;
  for(const [flags,len,ok] of [[6,4,false],[4,8,false],[6,8,true]]) {
    const f=assemble(guest(`movabs $0x1fedcba98,%rsi; ${setfs}
      lea dst(%rip),%rsi; ${getfs}; mov %rax,result(%rip)
      movabs $0xff00000000000001,%rsi; ${getfs}; mov %rax,result+8(%rip)
      lea result+16(%rip),%rsi; ${getfs}
      ${print("result",24)}; ${print("dst",len)}; ${exit37}`,
      `.data\nresult: .zero 24\n.section .dst,"aw",@progbits\ndst: .fill ${len},1,0x51`), layout(flags));
    const a=await compare(f); assert.equal(a.status,37);
    const out=Buffer.concat(a.output[0]), fault=BigInt.asUintN(64,-14n);
    assert.deepEqual(words(out.subarray(0,24)),[ok?0n:fault,fault,0x1fedcba98n]);
    if(ok)assert.equal(out.readBigUInt64LE(24),0x1fedcba98n);
    else assert.deepEqual(out.subarray(24),Buffer.alloc(len,0x51));
  }
});
test("the four-level SET_FS ceiling is a profile parameter, not the host's paging configuration",async()=>{
  const limit=(1n<<47n)-4096n;
  const f=assemble(guest(`movabs $0x${(limit-1n).toString(16)},%rsi; ${setfs}; mov %rax,out(%rip)
    movabs $0x${limit.toString(16)},%rsi; ${setfs}; mov %rax,out+8(%rip)
    lea out+16(%rip),%rsi; ${getfs}; ${print("out",24)}; ${exit37}`,".data\nout: .zero 24"));
  const n=spawnSync(f.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.status,37);
  const host=words(n.stdout); assert.equal(host[0],0n);
  // Linux may use 4 or 5 levels. Do not use a 5-level host as a 4-level boundary oracle.
  const denied=BigInt.asUintN(64,-1n);
  assert.ok((host[1]===denied&&host[2]===limit-1n)||(host[1]===0n&&host[2]===limit));
  const chunks=[];
  assert.equal(await run(translate(f.elf).bytes,(fd,b)=>{chunks.push(Buffer.from(b));return b.length;}),37);
  assert.deepEqual(words(Buffer.concat(chunks)),[0n,denied,limit-1n]);
});

test("two interleaved instances of one compiled module never see each other's FS",async()=>{
  const f=assemble(guest(`lea initial(%rip),%rsi; ${getfs}
    mov 8(%rsp),%r8; movzbl (%r8),%r8d
    lea first(%rip),%rsi; cmp $65,%r8d; je picked; lea second(%rip),%rsi
    picked: ${setfs}; ${print("mark",1)}
    mov %fs:0,%r8; mov %r8,initial+8(%rip); ${print("initial",16)}; ${exit37}`,
    ".data\nfirst: .quad 71\nsecond: .quad 99\nmark: .byte 42\ninitial: .fill 2,8,0xffffffff"));
  for(const [name,word] of [["A",71n],["B",99n]]) {
    const n=spawnSync(f.file,[],{argv0:name,timeout:1000}); assert.ifError(n.error); assert.equal(n.status,37);
    assert.deepEqual(words(n.stdout.subarray(1)),[0n,word]);
  }
  const m=await WebAssembly.compile(translate(f.elf).bytes);
  function instance(name,onMark) {
    const chunks=[];
    const e=new WebAssembly.Instance(m,{io:{write(fd,off,len){
      chunks.push(Buffer.from(new Uint8Array(e.memory.buffer,off,len)));
      if(len===1)onMark(); return len;
    }}}).exports;
    new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);
    new Uint8Array(e.memory.buffer)[e.strings(2)]=name.charCodeAt(0);
    return {chunks,start:()=>startWitness(e, 1,0,2)};
  }
  const second=instance("B",()=>{}), first=instance("A",()=>assert.equal(second.start(),37));
  assert.equal(first.start(),37);
  for(const [i,value] of [[first,71n],[second,99n]]) {
    assert.deepEqual(i.chunks[0],Buffer.from("*"));
    assert.deepEqual(words(i.chunks[1]),[0n,value]);
  }
});

test("the full 64-bit FS sum is checked; unsupported GS cannot secretly read FS",async()=>{
  for(const [body,signal] of [
    [`mov $8,%esi; ${setfs}; lea initial-8(%rip),%r9
       movabs $0x100000000,%r10; add %r10,%r9; mov %fs:(%r9),%r8`,"SIGSEGV"],
    [`mov $0x1004,%edi; lea initial(%rip),%rsi; mov $158,%eax; syscall`,"SIGILL"]]) {
    const f=assemble(guest(`${body}; mov $37,%r12d; ud2`,".data\ninitial: .quad 73"));
    const n=spawnSync(f.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.signal,signal);
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["reached",12],["value",8]]),{io:{write(){assert.fail("no I/O");}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.reached.value,0n); assert.equal(e.value.value,0n);
  }
});
test("fixed address ELF mappings cannot make the noncanonical hole (or Linux guard page) accessible",()=>{
  for(const [va,ok] of [[(1n<<47n)-8192n,true],[(1n<<47n)-4096n,false],
                         [1n<<47n,false],[0xffff800000001000n,false]]) {
    const f=assemble(guest(exit37),`ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); }
      SECTIONS { . = 0x${va.toString(16)}; .text : { *(.text) } :c }`);
    if(ok) assert.ok(WebAssembly.validate(translate(f.elf).bytes));
    else assert.throws(()=>translate(f.elf),RangeError);
  }
});

// Count actual Wasm function bodies and compare the shared service bytes;
// no timing or generated-source heuristic is used to claim deduplication.
function bodies(bytes) {
  let at=8;
  const leb=()=>{let n=0,k=0,b; do{b=bytes[at++];n+=(b&127)*2**k;k+=7;}while(b&128);return n;};
  while(at<bytes.length) {
    const id=bytes[at++],length=leb(),end=at+length;
    if(id!==10){ at=end;continue; }
    const n=leb();return Array.from({length:n},()=>{const len=leb(),start=at;at+=len;return bytes.slice(start,at);});
  }
  assert.fail("missing Wasm code section");
}
test("one generated syscall service for one or sixteen sites; none if no syscall occurs",async()=>{
  const images=[];
  for(const count of [1,16]) {
    const snippet=`lea result(%rip),%rsi; ${getfs}`;
    const f=assemble(guest(Array(count).fill(snippet).join("\n")+"\n"+exit37,".data\nresult: .quad -1"));
    const a=await compare(f); assert.equal(a.status,37);
    const code=bodies(a.bytes);
    assert.equal(code.length,a.blocks+4); // three process setup functions, one service
    images.push(code.at(-1));
  }
  assert.deepEqual(images[0],images[1]);
  const onlyTrap=translate(assemble(guest("ud2")).elf);
  assert.equal(bodies(onlyTrap.bytes).length,onlyTrap.blocks+3);
});
