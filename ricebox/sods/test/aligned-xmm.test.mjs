import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

// Deliberately make physical offsets disagree with guest alignment:
// 0x404010 maps to unaligned 0x300f; 0x404011 maps to aligned 0x3010.
const text=0x401001, va=0x404010, physical=va-text, ok="mov $37,%edi; "+halt;
const layout=flags=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${flags}); }
  SECTIONS { . = ${text}; .text : { *(.text) } :t . = ${va}; .data : { *(.data) } :d }`;
const dirty=0x8733ef762345aba9n;
const init=`movabs $0x${dirty.toString(16)},%r8; movq %r8,%xmm15; punpcklqdq %xmm15,%xmm15`;
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};
const wd=(x)=>BigInt.asUintN(64,x);
async function machine(elf) {
  return (await WebAssembly.instantiate(observeGlobals(translate(elf).bytes,[["after",14],["lo",22],["hi",23]]),
    {io:{write(){assert.fail("unexpected I/O");}}})).instance.exports;
}

test("guest alignment, not packed Wasm offset, controls complete aligned XMM loads and stores",async()=>{
  for(const [mn,store,address,delta,success] of [
    ["movaps",false,"rip",0,true],["movapd",true,"rip",0,true],
    ["movaps",true,"rip",1,false],["movapd",false,"rip",1,false],
    ["movaps",true,"sib",0,true],["movapd",false,"sib",0,true],
    ["movaps",false,"sib",1,false],["movapd",true,"sib",1,false],
    ["movups",false,"sib",1,true],["movupd",true,"rip",1,true],
    ["movdqa",false,"rip",0,true],["movdqa",true,"sib",0,true],
    ["movdqa",false,"sib",1,false],["movdqa",true,"rip",1,false],
    ["movdqu",false,"sib",1,true],["movdqu",true,"rip",1,true]]) {
    const ea=address==="rip" ? `slot+${delta}(%rip)` : `${delta-8}(%r12,%r9,4)`;
    const op=store?`${mn} %xmm15,${ea}`:`${mn} ${ea},%xmm15`;
    const f=assemble(guest(`${init}; lea slot(%rip),%r12; mov $2,%r9d; ${op}; mov $73,%r14d; ${ok}`,
      ".data\nslot: .byte "+Array.from({length:32},(_,i)=>i+1).join(",")),layout(6));
    const n=native(f), e=await machine(f.elf);
    if(success){assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);}
    else {assert.equal(n.signal,"SIGSEGV");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);}
    assert.equal(e.after.value,success?73n:0n);
    const expected=Buffer.from(Array.from({length:32},(_,i)=>i+1));
    const wanted=success&&!store?[expected.readBigUInt64LE(delta),expected.readBigUInt64LE(delta+8)]:[dirty,dirty];
    if(success&&store){expected.writeBigUInt64LE(dirty,delta);expected.writeBigUInt64LE(dirty,delta+8);}
    assert.deepEqual([wd(e.lo.value),wd(e.hi.value)],wanted);
    assert.deepEqual(Buffer.from(e.memory.buffer,physical,32),expected);
  }
});

test("the FS base participates in the alignment decision; a misaligned offset can name an aligned linear address",async()=>{
  for(const mn of ["movapd","movdqa"]) for(const delta of [-1,0]) {
    const f=assemble(guest(`${init}; lea slot+1(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
      mov $0,%r9d; ${mn} %xmm15,%fs:${delta}(%r9); mov $1,%r14d; ${ok}`,
      ".data\nslot: .fill 32,1,0x51"),layout(6));
    const n=native(f), e=await machine(f.elf), want=Buffer.alloc(32,0x51);
    if(delta===-1){assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);want.writeBigUInt64LE(dirty);want.writeBigUInt64LE(dirty,8);}
    else {assert.equal(n.signal,"SIGSEGV");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);}
    assert.equal(e.after.value,delta===-1?1n:0n);assert.deepEqual(Buffer.from(e.memory.buffer,physical,32),want);
  }
});

test("no partial lane update on protection failure or 15 declared bytes, even at a correctly aligned address",async()=>{
  for(const integer of [false,true]) for(const [flags,size,store,nativeOK] of [[4,16,true,false],[0,16,false,false],[6,15,true,true],[4,15,false,true]]) {
    const f=assemble(guest(`${init}; lea slot(%rip),%r12; ${integer?"movdqa":store?"movaps":"movapd"} ${store?"%xmm15,(%r12)":"(%r12),%xmm15"}
      mov $1,%r14d; ${ok}`,`.data\nslot: .fill ${size},1,0x51`),layout(flags));
    const n=native(f), e=await machine(f.elf);
    // Linux maps final page padding too; Sods authorizes the declared PT_LOAD only.
    if(nativeOK)assert.equal(n.status,37);else assert.equal(n.signal,"SIGSEGV");
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);
    assert.deepEqual([wd(e.lo.value),wd(e.hi.value)],[dirty,dirty]);
    assert.deepEqual(Buffer.from(e.memory.buffer,physical,size),Buffer.alloc(size,0x51));
  }
});

test("cold and register forms transfer both lanes without a memory alignment condition or flag change",async()=>{
  const f=assemble(guest(`mov $0x7fffffff,%r12d; add $1,%r12d; movups slot(%rip),%xmm9
    lea body(%rip),%rbp; call *%rbp; mov $1,%edi; lea out(%rip),%rsi; mov $0,%edx; mov $1,%eax; syscall
    and $0x8d5,%r11d; mov %r11,out+16(%rip); mov $24,%edx; mov $1,%eax; syscall; ${ok}; ud2
    body: movaps %xmm9,%xmm15; movapd %xmm15,%xmm8; movaps %xmm8,out(%rip); ret`,
    ".data\nslot: .quad 0x1289adef00aa55ff,-2\nout: .zero 24"),layout(6));
  const n=native(f), image=translate(f.elf), out=[];assert.equal(n.status,37);
  assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length;}),37);
  assert.equal(image.work.compiled,1);assert.deepEqual(Buffer.concat(out),n.stdout);
  assert.deepEqual([0,8,16].map(i=>n.stdout.readBigUInt64LE(i)),[0x1289adef00aa55ffn,(1n<<64n)-2n,0x894n]);
});

test("0F 29 register destinations use the r/m field; single REX.R and REX.B extend different registers",async()=>{
  const f=assemble(guest(`movups a(%rip),%xmm12; movups b(%rip),%xmm3
    movups b(%rip),%xmm5; movups a(%rip),%xmm11
    .byte 0x44,0x0f,0x29,0xe3; .byte 0x66,0x41,0x0f,0x29,0xeb
    movups %xmm12,out(%rip); movups %xmm3,out+16(%rip); movups %xmm5,out+32(%rip)
    movups %xmm11,out+48(%rip); mov $1,%edi; lea out(%rip),%rsi; mov $64,%edx; mov $1,%eax; syscall; ${ok}`,
    ".data\na: .quad 1,2\nb: .quad 3,4\nout: .zero 64"),layout(6));
  const r=await compare(f);assert.equal(r.status,37);
  const out=Buffer.concat(r.output[0]);assert.deepEqual(Array.from({length:8},(_,i)=>out.readBigUInt64LE(8*i)),
    [1n,2n,1n,2n,3n,4n,3n,4n]);
});

test("MOVDQA register aliases, REX.R/B and both encodings preserve both source lanes on a cold entry",async()=>{
  const f=assemble(guest(`movups a(%rip),%xmm3; movups b(%rip),%xmm12
    movups b(%rip),%xmm5; movups a(%rip),%xmm11; call *which(%rip)
    movups %xmm12,out(%rip); movups %xmm3,out+16(%rip); movups %xmm5,out+32(%rip); movups %xmm11,out+48(%rip)
    mov $1,%edi; lea out(%rip),%rsi; mov $64,%edx; mov $1,%eax; syscall; ${ok}; ud2
    late: .byte 0x66,0x44,0x0f,0x6f,0xe3; .byte 0x66,0x41,0x0f,0x7f,0xeb
      movdqa %xmm12,%xmm12; ret`,'.data\na: .quad 1,2\nb: .quad 7,9\nout: .zero 64\nwhich: .quad late'),layout(6));
  const n=native(f);assert.equal(n.status,37);
  const img=translate(f.elf),out=[];
  assert.equal(await run(img,(fd,bytes)=>{assert.equal(fd,1);out.push(Buffer.from(bytes));return bytes.length;}),37);
  assert.deepEqual(Buffer.concat(out),n.stdout);assert.equal(img.work.compiled,1);assert.equal(img.work.links,1);
  assert.deepEqual(Array.from({length:8},(_,i)=>n.stdout.readBigUInt64LE(i*8)),[1n,2n,1n,2n,7n,9n,7n,9n]);
});

test("MMX, VEX and conflicting mandatory prefixes never become an XMM MOVDQA",async()=>{
  for (const op of ["movq %mm1,%mm2","vmovdqa %xmm1,%xmm2",".byte 0x66,0xf3,0x0f,0x6f,0xd1"]) {
    for (const selected of [0,1]) {
      const f=assemble(guest(`mov $${selected},%eax; test %eax,%eax; je end; ${op}
        mov $73,%r14d; end: ${ok}`)),e=(await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}})).instance.exports;
      if (selected) assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      else assert.equal(startWitness(e,1,0,1),37);
    }
  }
});

test("cold MOVDQA checks the post-FS 16-byte span once as a read or a write, never committing a partial lane",async()=>{
  for(const [flags,size,store,delta,shouldPass] of [[2,16,true,-1,true],[2,16,false,-1,false],
    [6,15,true,-1,false],[6,15,false,-1,false],[6,32,false,0,false]]){
    const operand=`%fs:${delta}(%r12)`,f=assemble(guest(`${init}; lea slot+1(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
      mov $0,%r12d; lea cold(%rip),%r13; call *%r13; mov $1,%r14d; ${ok}; ud2
      cold: movdqa ${store?"%xmm15,"+operand:operand+",%xmm15"}; ret`,
      `.data\nslot: .fill ${size},1,0x51`),layout(flags));
    const n=native(f);
    if(delta===0) assert.equal(n.signal,"SIGSEGV");else assert.equal(n.status,37); // Linux PF_W permits reads; its page padding is mapped.
    const image=translate(f.elf),bytes=observeGlobals(image.bytes,[["after",14],["lo",22],["hi",23]]);
    const e=(await WebAssembly.instantiate(bytes,{io:{write(){assert.fail();}}})).instance.exports;
    const checks=[],resume=image.connect({...e,address(address,count,access){
      if(address>=BigInt(va)&&address<BigInt(va+size)) checks.push([address,count,access]);
      return e.address(address,count,access);
    }});
    assert.equal(startWitness(e,1,0,1),-2);
    if(shouldPass)assert.equal(await resume(),37);else await assert.rejects(resume(),WebAssembly.RuntimeError);
    const expected=Buffer.alloc(size,0x51);
    if(store&&shouldPass){expected.writeBigUInt64LE(dirty);expected.writeBigUInt64LE(dirty,8);}
    assert.deepEqual(Buffer.from(e.memory.buffer,physical,size),expected);
    assert.deepEqual([wd(e.lo.value),wd(e.hi.value),e.after.value],[dirty,dirty,shouldPass?1n:0n]);
    assert.deepEqual(checks,delta===0?[]:[[BigInt(va),16n,store?2:4]]); // misalignment precedes the range service
    assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
  }
});
