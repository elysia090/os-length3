import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const exit="mov $37,%edi; "+halt, str=["movsb","movsw","movsl","movsq"];
const put=(p,n)=>`mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};
const row=96, start=12, original=Buffer.from(Array.from({length:48},(_,i)=>(29*i+7)&255));

test("bare MOVS snapshots one full operand, even at overlapping offsets, and retires each index exactly once",async()=>{
  const cases=[],body=[],data=[];
  for(const [s,op] of str.entries())for(const df of [false,true])for(const diff of [-3,0,1,19]){
    const off=row*cases.length,w=1<<s,dst=start+diff,range="records+"+off;
    cases.push({df,w,dst});data.push(".byte "+Array.from(original).join(",")+"\n.zero 48");
    body.push(`lea ${range}+${start}(%rip),%rsi; lea ${range}+${dst}(%rip),%rdi
      movabs $0xffeeddccbbaa9911,%rcx; mov $0x7fffffff,%r8d; add $1,%r8d; ${df?"std":"cld"}
      ${op}; mov %rsi,${range}+48(%rip); mov %rdi,${range}+56(%rip); mov %rcx,${range}+64(%rip)
      ${put("records",0)}; mov %r11,%r10; and $0xcd5,%r10d; mov %r10,${range}+72(%rip); cld
      lea ${range}(%rip),%r8; sub %r8,${range}+48(%rip); sub %r8,${range}+56(%rip)`);
  }
  const f=assemble(guest(body.join("\n")+"\n"+put("records",row*cases.length)+"; "+exit,
    ".data\nrecords:\n"+data.join("\n")));
  const a=await compare(f);assert.equal(a.status,37);const all=Buffer.concat(a.output[0]);assert.equal(all.length,row*cases.length);
  for(const [i,{df,w,dst}] of cases.entries()){
    const b=all.subarray(i*row,(i+1)*row),bytes=Buffer.from(original);
    original.copy(bytes,dst,start,start+w);assert.deepEqual(b.subarray(0,48),bytes);
    const inc=df?-w:w;
    assert.deepEqual([48,56,64,72].map(k=>b.readBigUInt64LE(k)),[BigInt(start+inc),BigInt(dst+inc),0xffeeddccbbaa9911n,BigInt(0x894+(df?0x400:0))]);
  }
});

test("FS applies to the source only; RSI advances as a raw offset even when its linear source wraps modulo 64 bits",async()=>{
  const f=assemble(guest(`lea src+16(%rip),%rsi; mov $0x1002,%edi; mov $158,%eax; syscall
    mov $-13,%rsi; lea result(%rip),%rdi; std; .byte 0x64,0x48,0xa5
    mov %rsi,result+8(%rip); lea result(%rip),%rbx; sub %rbx,%rdi; mov %rdi,result+16(%rip)
    cld; ${put("result",24)}; ${exit}`,
    ".data\nsrc: .byte "+Array.from(original).join(",")+"\nresult: .zero 24"));
  const a=await compare(f);assert.equal(a.status,37);const b=Buffer.concat(a.output[0]);
  assert.deepEqual(b.subarray(0,8),original.subarray(3,11));assert.equal(b.readBigInt64LE(8),-21n);assert.equal(b.readBigInt64LE(16),-8n);
});

const layout=(a,b)=>`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); s PT_LOAD FLAGS(${a}); d PT_LOAD FLAGS(${b}); }
 SECTIONS { . = 0x402000; .text : { *(.text) } :text . = 0x406000; .s : { *(.s) } :s . = 0x408000; .d : { *(.d) } :d }`;
test("a faulting whole source or destination leaves both indices, RCX, flags and even the writable destination prefix untouched",async()=>{
  for(const [sperm,dperm,so,doff,good] of [[4,6,4088,4088,true],[4,6,4089,4088,false],[4,6,4088,4089,false],
    [0,6,4088,4088,false],[4,4,4088,4088,false],[0,4,4088,4088,false],[4,2,4088,4088,true]]){
    const f=assemble(guest(`lea src+${so}(%rip),%rsi; lea dst+${doff}(%rip),%rdi; movabs $0xfedcba9876543210,%rcx
      mov $0x7fffffff,%r8d; add $1,%r8d; std; movsq; mov $1,%r15d; cld; ${exit}`,
      '.section .s,"aw"\nsrc:.fill 4096,1,0x37\n.section .d,"aw"\ndst:.fill 4096,1,0xa5'),layout(sperm,dperm));
    const n=native(f);if(good)assert.equal(n.status,37);else assert.equal(n.signal,"SIGSEGV");
    const names=[["si",6],["di",7],["cnt",1],["flags",16],["after",15]];
    const e=(await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,names),{io:{write(){assert.fail();}}})).instance.exports;
    const mem=()=>Buffer.from(new Uint8Array(e.memory.buffer,0x6000,4096));
    if(good){assert.equal(startWitness(e,1,0,1),37);assert.deepEqual(mem().subarray(-8),Buffer.alloc(8,0x37));assert.equal(e.after.value,1n);}
    else{assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.deepEqual(mem(),Buffer.alloc(4096,0xa5));
      assert.equal(e.si.value,BigInt(0x406000+so));assert.equal(e.di.value,BigInt(0x408000+doff));assert.equal(BigInt.asUintN(64,e.cnt.value),0xfedcba9876543210n);
      assert.equal(e.flags.value&0xcd5n,0xc94n);assert.equal(e.after.value,0n);}
  }
});

test("a cold MOVS checks source R then destination W once, and the warm revisit decodes nothing",async()=>{
  for(const mode of ["ok","srcfault","dstfault"]){
    const src=mode==="srcfault"?0x990000:0x500000,dst=mode==="dstfault"?0x980000:0x500008;
    const f=assemble(guest(`mov $${src},%esi; mov $${dst},%edi; mov $2,%r14d; cld; again: call *target(%rip); dec %r14d; jne again; ${exit}
      cold: movsw; ret`,'.data\n.word 0x1234,0x6789,0,0,0,0\ntarget:.quad cold'),undefined,["-Tdata=0x500000"]);
    const n=native(f);if(mode==="ok")assert.equal(n.status,37);else assert.equal(n.signal,"SIGSEGV");
    const image=translate(f.elf),api=(await WebAssembly.instantiate(image.bytes,{io:{write(){assert.fail();}}})).instance.exports;
    const obs=[],resume=image.connect({...api,address(a,l,p){
      if(l===2n)obs.push([a,p]);return api.address(a,l,p);
    }});
    assert.equal(startWitness(api,1,0,1),-2);
    if(mode==="ok"){assert.equal(await resume(),37);assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
      assert.equal(new DataView(api.memory.buffer).getUint32(api.address(0x500008n,4n,4),true),0x67891234);}
    else await assert.rejects(resume(),WebAssembly.RuntimeError);
    const S=BigInt(src),D=BigInt(dst);assert.deepEqual(obs,mode==="srcfault"?[[S,4]]:mode==="dstfault"?[[S,4],[D,2]]:[[S,4],[D,2],[S+2n,4],[D+2n,2]]);
  }
});

test("bare MOVS does not silently stand in for REPNE, address-size override, or illegal LOCK",async()=>{
  for(const [op,nativeSignal] of [[".byte 0xf2,0xa4",null],[".byte 0x67,0xa4",null],[".byte 0xf0,0xa4","SIGILL"]])for(const selected of [0,1]){
    const f=assemble(guest(`lea src(%rip),%rsi; lea dst(%rip),%rdi; mov $1,%ecx; mov $${selected},%edx
      test %edx,%edx; je done; ${op}; done: ${exit}`,".data\nsrc:.byte 7\ndst:.byte 0"));
    const n=native(f);if(nativeSignal&&selected)assert.equal(n.signal,nativeSignal);else assert.equal(n.status,37);
    if(selected)await assert.rejects(run(translate(f.elf).bytes,()=>assert.fail()),WebAssembly.RuntimeError);
    else assert.equal(await run(translate(f.elf).bytes,()=>assert.fail()),37);
  }
});

test("MOVS invalidates a known RSI jump target but not a distinct untouched RCX target",async()=>{
  for(const reg of ["rsi","rcx"]){
    const f=assemble(guest(`lea first(%rip),%rsi; lea cell(%rip),%rdi; lea first(%rip),%rcx
      cld; movsq; jmp *%${reg}; .p2align 3
      first: mov $37,%edi; jmp done; .org first+8; mov $73,%edi; done: ${halt}`,".data\ncell:.quad 0"));
    const n=native(f);assert.equal(n.status,reg==="rsi"?73:37);
    if(reg==="rsi")await assert.rejects(run(translate(f.elf).bytes,()=>assert.fail()),WebAssembly.RuntimeError);
    else assert.equal(await run(translate(f.elf).bytes,()=>assert.fail()),37);
  }
});

test("bare MOVSB retires both full 64-bit string pointers above 4 GiB",async()=>{
  const origin=0x100406000n;
  const layout=`ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x100402000; .text : { *(.text) } :x . = 0x100406000; .data : { *(.data) } :d }`;
  const f=assemble(guest(`lea src(%rip),%rsi; lea dst(%rip),%rdi; cld; movsb
    mov %rsi,ptrs(%rip); mov %rdi,ptrs+8(%rip); ${put("ptrs",16)}; ${put("dst",2)}; ${exit}`,
    ".data\nsrc: .byte 0x6a,0x3c\ndst: .byte 0x77,0xbb\nptrs: .zero 16"),layout);
  const a=await compare(f);assert.equal(a.status,37);const out=Buffer.concat(a.output[0]);
  assert.equal(out.length,18);assert.equal(out.readBigUInt64LE(0),origin+1n);
  assert.equal(out.readBigUInt64LE(8),origin+3n);assert.deepEqual(out.subarray(16),Buffer.from([0x6a,0xbb]));
});
