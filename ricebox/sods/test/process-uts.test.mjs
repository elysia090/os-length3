import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";
import {meterFunction,observeGlobals} from "./observe-globals.mjs";

const end="mov $37,%edi; "+halt, fields=["Sods","sods","user-mode","unversioned","x86_64",""];
const size=390, record=Buffer.alloc(size);
fields.forEach((s,i)=>record.write(s,65*i,"ascii"));
const put=(p,n)=>`mov $1,%eax; mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const native=f=>{const a=spawnSync(f.file,[],{timeout:1000});assert.ifError(a.error);assert.equal(a.signal,null);assert.equal(a.status,37);return a.stdout;};
const result=async(f)=>{const buf=[];const status=await run(translate(f.elf).bytes,(fd,data)=>{assert.equal(fd,1);buf.push(Buffer.from(data));return data.length;});assert.equal(status,37);return Buffer.concat(buf);};
const baseline=assemble(guest(`lea block+4(%rip),%rdi; movabs $0x10000003f,%rax; mov $-1,%esi; mov $123,%edx; syscall
    mov %rax,rc(%rip); ${put("block",398)}; ${put("rc",8)}; ${end}`,".data\nblock:.fill 398,1,0xa5\nrc:.quad -1"));
function nativeRecord() {
  const out=native(baseline);assert.equal(out.length,406);assert.equal(out.readBigInt64LE(398),0n);
  assert.ok(out.subarray(0,4).equals(Buffer.alloc(4,0xa5))&&out.subarray(394,398).equals(Buffer.alloc(4,0xa5)));
  const value=out.subarray(4,394);for(let n=0;n<6;n++)assert.ok(value.subarray(n*65,(n+1)*65).includes(0));
  assert.ok(value.subarray(0,6).equals(Buffer.from("Linux\0"))&&value.subarray(260,267).equals(Buffer.from("x86_64\0")));
  return value; // only compare native bytes in memory; do not print host names or release strings
}

test("raw uname holds the six Linux ABI fields, with the truthful kernel-less guest identity and complete zero padding",async()=>{
  nativeRecord();const out=await result(baseline);
  assert.deepEqual(out,Buffer.concat([Buffer.alloc(4,0xa5),record,Buffer.alloc(4,0xa5),Buffer.alloc(8)]));
  assert.deepEqual(WebAssembly.Module.imports(await translate(baseline.elf).module()),[{module:"io",name:"write",kind:"function"}]);
});

const tree=(p)=>`ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(${p}); }
  SECTIONS { . = 0x402000; .text : { *(.text) } :x . = 0x408000; .a : { *(.a) } :a .b : { *(.b) } :b }`;
test("uname copies only the authorized prefix at a real write boundary, including field seams; EFAULT is a return, not a guest trap",async()=>{
  const reference=nativeRecord();
  for(const [available,perm] of [[0,4],[1,4],[64,4],[65,4],[66,4],[129,4],[194,4],[260,4],[325,4],[389,4],[390,4],[13,2],[128,6]]){
    const start=4096-available,full=available>=size||(perm&2)!==0,done=full?size:available;
    // The same unmodified ELF records the return, then attempts physical
    // output. PF_W-only is readable by this native CPU; Sods does not claim
    // that permission, so inspect its completed guest bytes without loading
    // through that guest mapping a second time.
    const f=assemble(guest(`lea a+${start}(%rip),%rdi; mov $63,%eax; syscall; mov %rax,a(%rip)
      ${put("a",4096)}; ${put("b",4096)}; ${end}`,
      '.section .a,"aw"\na:.fill 4096,1,0xa5\n.section .b,"aw"\nb:.fill 4096,1,0xa5'),tree(perm));
    const n=native(f);assert.equal(n.length,8192);assert.equal(n.readBigInt64LE(0),full?0n:-14n);
    assert.ok(n.subarray(start,start+done).equals(reference.subarray(0,done)),"native writable prefix");
    assert.ok(n.subarray(start+done).equals(Buffer.alloc(8192-start-done,0xa5)),"native tail unchanged");
    const e=(await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(fd,off,n){assert.equal(fd,1);return n;}}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);
    const observed=Buffer.from(e.memory.buffer,0x408000-0x402000,8192),expected=Buffer.alloc(8192,0xa5);
    expected.writeBigInt64LE(full?0n:-14n);record.copy(expected,start,0,done);assert.deepEqual(observed,expected);
  }
});

test("a high or null user pointer is not truncated to a valid low address or treated as a query",async()=>{
  for(const ptr of ["0","0x100408000","0x8000000000000000"]){
    const f=assemble(guest(`movabs $${ptr},%rdi; mov $63,%eax; syscall; mov %rax,log(%rip)
      ${put("log",8)}; ${put("good",8)}; ${end}`,
      '.section .a,"aw"\ngood:.fill 390,1,0xa5\nlog:.quad 0\n.section .b,"aw"\n.byte 0'),tree(6));
    const n=native(f),x=await result(f);assert.equal(n.readBigInt64LE(0),-14n);assert.deepEqual(x,n);
    assert.deepEqual(x.subarray(8),Buffer.alloc(8,0xa5));
  }
});

test("rewriting the returned bytes cannot change the next guest uname or an independent instance",async()=>{
  const f=assemble(guest(`lea out(%rip),%rdi; mov $63,%eax; syscall; movq $0x75,out(%rip)
    ${put("out",8)}; lea out(%rip),%rdi; mov $63,%eax; syscall; ${put("out",390)}; ${end}`,".data\nout:.fill 390,1,0xa5"));
  const m=await translate(f.elf).module(),expected=Buffer.concat([Buffer.from([0x75,0,0,0,0,0,0,0]),record]);
  const make=async()=>{const chunks=[];let e;({exports:e}=await WebAssembly.instantiate(m,{io:{write(fd,off,n){
    assert.equal(fd,1);chunks.push(Buffer.from(new Uint8Array(e.memory.buffer,off,n)));return n;
  }}}));return {e,chunks};};
  const a=await make(),b=await make();assert.notEqual(a.e.memory,b.e.memory);
  for(const {e,chunks} of [b,a]){assert.equal(startWitness(e,1,0,1),37);assert.deepEqual(Buffer.concat(chunks),expected);}
});

test("uname probes a whole output once; short adjacent mappings compose, but no search jumps over a guard",async()=>{
  const x=0x402000,d=0x408000;
  // The last two fixtures deliberately have sub-page permissions: they test
  // the declared ELF mapping model, not Linux's hardware page granularity.
  for(const [lens,perms,delivered] of [
    [[394],[6],390],[[79,69,102,144],[6,2,6,6],390],[[79,69,102,144],[6,2,4,6],146]
  ]){
    const names=lens.map((_,i)=>"s"+i),phdr=names.map((s,i)=>s+" PT_LOAD FLAGS("+perms[i]+");").join(" ");
    const sections=names.map(s=>`.${s} : { *(.${s}) } :${s}`).join(" ");
    const layout=`ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); ${phdr} } SECTIONS {
      . = ${x}; .text : { *(.text) } :x . = ${d}; ${sections} }`;
    const data=names.map((s,i)=>`.section .${s},"aw"\n.fill ${lens[i]},1,0xa5`).join("\n");
    const f=assemble(guest(`mov $${d+2},%edi; mov $63,%eax; syscall; mov %rax,%r12; ${end}`,data),layout);
    const instrumented=meterFunction(translate(f.elf).bytes,[0x7e,0x7e,0x7f],[0x7f]);
    const e=(await WebAssembly.instantiate(observeGlobals(instrumented,[["calls",13],["status",12]]),{io:{write(){assert.fail();}}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);assert.equal(e.status.value,delivered===390?0n:-14n);
    const expect=Buffer.alloc(394,0xa5);record.copy(expect,2,0,delivered);
    assert.deepEqual(Buffer.from(e.memory.buffer,d-x,394),expect);
    if(lens.length===1)assert.equal(e.calls.value,1n);
    else{const crossed=delivered===390?3:2;assert.ok(e.calls.value>BigInt(crossed));
      assert.ok(e.calls.value<=BigInt(crossed*11+2));} // 1 full + 1 byte + at most 9 binary probes per seam
  }
});

test("uts bytes do not alias the last signal disposition or its prior-action record",async()=>{
  const f=assemble(guest(`lea before(%rip),%rdi; mov $63,%eax; syscall; mov %rax,ret(%rip)
    mov $64,%edi; lea action(%rip),%rsi; lea old(%rip),%rdx; mov $8,%r10d; mov $13,%eax; syscall; mov %rax,ret+8(%rip)
    lea after(%rip),%rdi; mov $63,%eax; syscall; mov %rax,ret+16(%rip)
    ${put("before",390)}; ${put("after",390)}; ${put("ret",24)}; ${put("old",32)}; ${end}`,
    ".data\n.balign 8\naction:.quad 0x3179,0,0,3\nold:.fill 32,1,0xa5\nret:.fill 24,1,0xee\nbefore:.fill 390,1,0xcc\nafter:.fill 390,1,0xbb"));
  const n=native(f);assert.equal(n.length,836);assert.deepEqual(n.subarray(0,390),n.subarray(390,780));
  assert.deepEqual(n.subarray(780),Buffer.alloc(56)); // all three returned zero; the former action was empty
  assert.deepEqual(await result(f),Buffer.concat([record,record,Buffer.alloc(56)]));
});
