import assert from "node:assert/strict";
import test from "node:test";
import {spawnSync} from "node:child_process";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";

const exit="mov $37,%edi; "+halt, errno=n=>BigInt.asUintN(64,BigInt(n));
const arg=(v,r)=>typeof v==="string" ? `lea ${v}(%rip),%${r}` : `movabs $${v},%${r}`;
const mask=(how,set,old,size=8)=>`${arg(how,"rdi")}; ${arg(set,"rsi")}; ${arg(old,"rdx")}; ${arg(size,"r10")}; movabs $0x10000000e,%rax; syscall`;
const put=(p,n)=>`mov $1,%eax; mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(8*i));
const initial=0x1122334455667788n, filtered=initial&~0x40100n, sentinel=0xa5a5a5a5a5a5a5a5n;

test("raw signal set honors size, input, operation, commit, then prior-mask output, in that order",async()=>{
  const calls=[[2,"clear",0], [0x100000002n,"both","p0"],[125,0,"p1"],[1,"one","p2"],[0,0,"p3"],
    [91,1,1,0x100000008n],[91,1,1],[91,"clear","untouched"],[2,"one",0x100406000n],[99,0,"q0"],
    [0,"same","same"],[0,0,"q1"],[2,"pair","pair+3"],[0,0,"q2"],[77,0,0]];
  const f=assemble(guest(calls.map((a,i)=>mask(...a)+`; mov %rax,res+${8*i}(%rip)`).join("\n")+
    "\n"+put("res",8*calls.length)+"; "+put("p0",72)+"; "+put("pair",16)+"; "+exit,
    `.data\nres: .zero ${8*calls.length}\np0: .quad -1\np1: .quad -1\np2: .quad -1\np3: .quad -1
      untouched: .quad 0xa5a5a5a5a5a5a5a5\nq0: .quad 0\nsame: .quad 0x800\nq1: .quad 0\nq2: .quad 0
      both: .quad 0x8000000000040b00\none: .quad 0x200\nclear: .quad 0
      pair: .quad 0x1122334455667788,0xa5a5a5a5a5a5a5a5`));
  const a=await compare(f);assert.equal(a.status,37);const out=Buffer.concat(a.output[0]);
  const expected=[0,0,0,0,0,-22,-14,-22,-14,0,0,0,0,0,0].map(errno);
  assert.deepEqual(words(out.subarray(0,8*calls.length)),expected);
  assert.deepEqual(words(out.subarray(8*calls.length,8*(calls.length+9))),
    [0n,0x8000000000000a00n,0x8000000000000a00n,0x8000000000000800n,sentinel,0x200n,0x200n,0xa00n,filtered]);
  const pair=Buffer.alloc(16,0xa5);pair.writeBigUInt64LE(initial);pair.writeBigUInt64LE(0xa00n,3);
  assert.deepEqual(out.subarray(8*(calls.length+9)),pair);
});

const trueEdge=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
  SECTIONS { . = 0x402000; .text : { *(.text) } :t . = 0x406000;
  .data : { *(.data) . = ALIGN(4096); *(.edge) } :d }`;
test("a faulting input does not commit; a faulting prior-mask output commits the new mask and copies exactly its writable prefix",async()=>{
  const body=[];
  for(let k=1;k<=8;k++)body.push(`movabs $0xa5a5a5a5a5a5a5a5,%r8; mov %r8,bound-8(%rip)
    ${mask(2,"orig",0)}; ${mask(2,`bound-${k}`,"prior")}; mov %rax,record(%rip)
    ${mask(0,0,"record+8")}; ${mask(2,"orig",0)}
    ${mask(2,"next",`bound-${k}`)}; mov %rax,record+16(%rip); ${mask(0,0,"record+24")}
    mov bound-8(%rip),%r8; mov %r8,record+32(%rip); ${put("record",40)}`);
  const f=assemble(guest(body.join("\n")+"\n"+exit,`.data\nrecord:.zero 40\nprior:.quad 0\norig:.quad 0x1122334455667788\nnext:.quad 0x800
    .section .edge,"aw"\n.balign 4096\n.zero 4096\nbound:`),trueEdge);
  const a=await compare(f);assert.equal(a.status,37);const out=Buffer.concat(a.output[0]);assert.equal(out.length,8*40);
  const old=Buffer.alloc(8);old.writeBigUInt64LE(filtered);
  for(let k=1;k<=8;k++){
    const off=(k-1)*40,ret=k===8?0n:errno(-14),bytes=Buffer.alloc(8,0xa5);old.copy(bytes,8-k,0,k);
    assert.deepEqual(words(out.subarray(off,off+32)),[ret,k===8?sentinel&~0x40100n:filtered,ret,0x800n]);
    assert.deepEqual(out.subarray(off+32,off+40),bytes);
  }
});

test("a mask word may span two adjacent authorized mappings; set is fully captured even when oldset is its alias",async()=>{
  const map=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x402000; .text : { *(.text) } :t . = 0x406000; .a : { *(.a) } :a
    . = 0x407000; .b : { *(.b) } :b }`;
  const f=assemble(guest(`${mask(2,"saved",0)}; ${mask(2,"edge","edge")}; mov %rax,status(%rip);
    ${mask(0,0,"now")}; ${put("status",16)}; ${put("edge",4)}; ${put("edge+4",4)}; ${exit}`,
    `.section .a,"aw"\nsaved: .quad 0x1122334455667788\nstatus:.quad -1\nnow:.quad 0\n.zero 4068\nedge:.long 0x00000b00
      .section .b,"aw"\n.long 0x80000000`),map);
  const a=await compare(f);assert.equal(a.status,37);assert.deepEqual(words(Buffer.concat(a.output[0])),[0n,0x8000000000000a00n,filtered]);
});

test("masks are per instance, not inherited from a previously running or nested guest",async()=>{
  const f=assemble(guest(`mov 8(%rsp),%r8; movzbl (%r8),%r8d; mov %r8,new(%rip)
    ${mask(2,"new","old")}; ${put("mark",1)}; ${mask(0,0,"now")}; ${put("old",16)}; ${exit}`,
    ".data\nmark:.byte 42\nnew:.quad 0\nold:.quad -1\nnow:.quad -1"));
  const m=await WebAssembly.compile(translate(f.elf).bytes);
  function launch(name,nested){
    const seen=[];const e=new WebAssembly.Instance(m,{io:{write(_fd,p,len){
      seen.push(Buffer.from(new Uint8Array(e.memory.buffer,p,len)));if(len===1)nested();return len;}}}).exports;
    new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);new Uint8Array(e.memory.buffer)[e.strings(2)]=name.charCodeAt(0);
    return {seen,start:()=>startWitness(e,1,0,2)};
  }
  const b=launch("B",()=>{}),a=launch("A",()=>assert.equal(b.start(),37));assert.equal(a.start(),37);
  for(const [name,p] of [["A",a],["B",b]]){
    const n=spawnSync(f.file,[],{argv0:name,timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
    assert.equal(n.stdout.readBigUInt64LE(9),BigInt(name.charCodeAt(0))); // Linux may inherit the parent's initial mask.
    assert.deepEqual(words(Buffer.concat(p.seen).subarray(1)),[0n,BigInt(name.charCodeAt(0))]);
  }
});

test("pending signals and the alternate stack keep Linux's checks, order and records",async()=>{
  const old=i=>`old+${24*i}`, calls=[
    [127,"pend",8],[127,"pend+8",3],[127,"pend+16",9],[127,1,8],[127,1,0],
    [131,0,old(0)],[131,"bad",old(1)],[131,"small",old(2)],[131,1,old(3)],[131,"stack",old(4)],
    [131,0,1],[131,"stack",0],[131,"disarm",old(5)],[131,"off",old(6)],[131,0,old(7)],[131,0,0]];
  const load=(v,reg)=>typeof v==="string"?`lea ${v}(%rip),%${reg}`:`mov $${v},%${reg}`;
  const call=([nr,a,b],i)=>`${load(a,"rdi")}; ${load(b,"rsi")}; mov $${nr},%eax; syscall; mov %rax,res+${8*i}(%rip)`;
  // With the stack pointer inside the alternate stack, only a query succeeds.
  const inside=[[131,0,old(8)],[131,"stack",0],[131,"disarm",old(9)]], n=calls.length, count=n+1+inside.length;
  const f=assemble(guest([...calls.map(call),call([131,"stack",0],n),"mov %rsp,%r15; lea area+4096(%rip),%rsp",
    ...inside.map((c,i)=>call(c,n+1+i)),"mov %r15,%rsp",
    put("res",8*count),put("pend",24),put("old",240),exit].join("\n"),
    `.data\nres:.zero ${8*count}\npend:.fill 24,1,0xa5\nold:.fill 240,1,0xa5
      bad:.quad area,4,8192\nsmall:.quad area,0,2047\nstack:.quad area,0,8192\ndisarm:.quad area,0x80000000,8192\noff:.quad area,2,8192
      area:.zero 8192`));
  const out=await compare(f);assert.equal(out.status,37);
  assert.deepEqual(words(Buffer.concat(out.output[0]).subarray(0,8*count)),
    [0,0,-22,-14,0,0,-22,-12,-14,0,-14,0,0,0,0,0,0,0,-1,-1].map(errno));
});

test("user copies obey permissions on both sides of an adjacent PT_LOAD boundary",async()=>{
  for(const [rightFlags,writing] of [[0,false],[4,true]]){
    const layout=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(${rightFlags}); }
      SECTIONS { . = 0x402000; .text : { *(.text) } :t . = 0x406000; .a : { *(.a) } :a
      . = 0x407000; .b : { *(.b) } :b }`;
    const f=assemble(guest(`${mask(2,"saved",0)}; ${mask(2,writing?"next":"edge",writing?"edge":"old")}
      mov %rax,rc(%rip); ${mask(0,0,"now")}; ${put("rc",24)}; ${put("edge",4)}; ${writing?put("right",4):""}; ${exit}`,
      `.section .a,"aw"\nsaved:.quad 0x1122334455667788\nnext:.quad 0x800\nrc:.quad 0\nnow:.quad 0\nold:.quad 0xa5a5a5a5a5a5a5a5
      .org 4092\nedge:.long 0xa5a5a5a5\n.section .b,"aw"\nright:.long 0x31415926`),layout);
    const a=await compare(f),out=Buffer.concat(a.output[0]);assert.equal(a.status,37);
    assert.deepEqual(words(out.subarray(0,24)),[errno(-14),writing?0x800n:filtered,sentinel]);
    assert.equal(out.readUInt32LE(24),writing?Number(filtered&0xffffffffn):0xa5a5a5a5);
    if(writing)assert.equal(out.readUInt32LE(28),0x31415926);
  }
});
