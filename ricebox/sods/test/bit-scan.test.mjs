import assert from "node:assert/strict";
import test from "node:test";
import {spawnSync} from "node:child_process";
import {assemble, guest, halt, startWitness, translate, agrees} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";
const done="mov $37,%edi; "+halt,old=0xdead256abeef1234n;
const native=f=>{const r=spawnSync(f.file,[],{timeout:1500});assert.ifError(r.error);return r;};
test("BSF/BSR read the selected lane and return a bit index; only ZF, not an undefined zero-input result, is a Linux obligation",async()=>{
  const code=[],cases=[];
  for(const op of ["bsf","bsr"])for(const w of [16,32,64])for(const value of [0n,1n,2n,0x4100n,1n<<BigInt(w-1),(1n<<BigInt(w))-1n,0x8000000100000000n]){
    const i=cases.length,same=i%4===0, dest=i%2===0?"r12":"rbx",source=same?dest:dest==="r12"?"rbx":"r12";
    const low=r=>r==="rbx"?({16:"%bx",32:"%ebx",64:"%rbx"}[w]):"%r12"+({16:"w",32:"d",64:""}[w]);
    const x=BigInt.asUintN(w,value),idx=x===0n?null:op==="bsr"?BigInt(x.toString(2).length-1):BigInt((x&-x).toString(2).length-1);
    const orig=same?value:old;
    const result=(w===16?orig&~0xffffn:0n)|(idx===null?BigInt.asUintN(w,orig):idx);
    cases.push({idx,result,source:same?result:value,alias:same,flags:(x===0n?0x40n:0n)|(i%3?0x400n:0n)});
    code.push(`movabs $0x${old.toString(16)},%${dest}; movabs $0x${value.toString(16)},%${source}; cmp %rbp,%rbp; ${i%3?"std":"cld"}
      ${op}${({16:"w",32:"l",64:"q"}[w])} ${low(source)},${low(dest)}
      mov %${dest},rows+${i*24}(%rip); mov %${source},rows+${i*24+8}(%rip)
      mov $39,%eax; syscall; and $0x440,%r11; mov %r11,rows+${i*24+16}(%rip)`);
  }
  const len=cases.length*24,f=assemble(guest(code.join("\n")+`\ncld; lea rows(%rip),%rsi; mov $${len},%edx; mov $1,%edi; mov $1,%eax; syscall; ${done}`,'.data\nrows:.zero '+len));
  const linux=native(f),parts=[];assert.equal(linux.status,37);assert.equal(await run(translate(f.elf),(fd,out)=>{parts.push(Buffer.from(out));return out.length;}),37);
  const wasm=Buffer.concat(parts);assert.equal(wasm.length,len);
  cases.forEach((v,i)=>{const a=i*24;assert.equal(wasm.readBigUInt64LE(a),v.result);assert.equal(wasm.readBigUInt64LE(a+8),v.source);
    if(v.idx!==null)assert.equal(linux.stdout.readBigUInt64LE(a),v.result);
    if(!v.alias||v.idx!==null)assert.equal(linux.stdout.readBigUInt64LE(a+8),v.source);
    for(const channel of [wasm,linux.stdout])assert.equal(channel.readBigUInt64LE(a+16),v.flags);});
});
test("a bit scan reads exactly its source width, with no write permission or partial flag/register retirement on fault",async()=>{
  for(const bits of [16,32,64])for(const sufficient of [false,true]){
    const width=bits/8,space=sufficient?width:width-1,suf=({16:"w",32:"l",64:"q"}[bits]),r=({16:"%r12w",32:"%r12d",64:"%r12"}[bits]);
    const f=assemble(guest(`movabs $0xdead256abeef1234,%r12; lea arg(%rip),%r13; xor %eax,%eax; std
      bsr${suf} (%r13),${r}; mov $1,%r15d; cld; ${done}`,'.section .rodata\n.fill '+(4096-space)+',1,0\narg:.fill '+space+',1,0x80\n.section .guard,"a"\n.fill 4096,1,0x63'),
      'PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(4); g PT_LOAD FLAGS(0); } SECTIONS { . = 0x401000; .text : { *(.text) } :c . = 0x408000;  .rodata : { *(.rodata) } :d . = 0x409000; .guard : { *(.guard) } :g /DISCARD/ : { *(.note*) } }');
    const n=native(f),im=translate(f.elf);const e=(await WebAssembly.instantiate(observeGlobals(im.bytes,[["dest",12],["fl",16],["after",15]]),{io:{write(){assert.fail();}}})).instance.exports;
    if(sufficient){assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);assert.equal(e.after.value,1n);}
    else {assert.equal(n.signal,"SIGSEGV");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      assert.equal(BigInt.asUintN(64,e.dest.value),old);assert.equal(e.fl.value&0x440n,0x440n);assert.equal(e.after.value,0n);}
  }
});
test("F3 0F BC scans like BSF, F3 0F BD is refused rather than run as BSR",async()=>{
  const scan=(byte,skip)=>assemble(guest(`mov $32,%rbx; ${skip?"jmp stop;":""} .byte 0xf3,0x48,0x0f,${byte},0xcb; stop: ${done}`));
  for(const skip of [false,true])assert.equal(await agrees(scan(0xbc,skip)),37);
  assert.equal(await agrees(assemble(guest(`mov $0x5000,%ebx; rep bsf %rbx,%rdi; ${halt}`))),12);
  assert.equal(await agrees(scan(0xbd,true)),37);
  await assert.rejects(run(translate(scan(0xbd,false).elf),()=>assert.fail()),WebAssembly.RuntimeError);
});
