import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const ok="mov $37,%edi; "+halt,base=0x61abcdef8932e75an,other=0x7a92f3312478b409n;
const output=n=>`mov $1,%edi; lea out(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const hx=x=>"0x"+BigInt.asUintN(64,x).toString(16);
const rows=(buf)=>Array.from({length:buf.length/8},(_,i)=>buf.readBigUInt64LE(8*i));
const layout=(va,flags)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${flags}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :t . = ${va}; .data : { *(.data) } :d }`;
const parity=x=>(x.toString(2).split("1").length-1)%2===0;
const logical=new Set(["and","or","xor","test"]),observe=new Set(["cmp","test"]);
function answer(op,bits,a,b,carry) {
  const sign=1n<<BigInt(bits-1),mask=2n*sign-1n;
  const math=op==="add"||op==="inc"?a+b:op==="sub"||op==="cmp"||op==="dec"?a-b:
             op==="and"||op==="test"?a&b:op==="or"?a|b:a^b;
  const r=math&mask;
  let flags=(r===0n?64n:0n)|(r&sign?128n:0n)|(parity(r&255n)?4n:0n);
  if(!logical.has(op)){
    const plus=op==="add"||op==="inc";
    const of=plus?(~(a^b)&(a^r)&sign):((a^b)&(a^r)&sign);
    if(of)flags|=2048n;
    if((a^b^r)&16n)flags|=16n;
    if(op==="inc"||op==="dec"?carry:math<0n||math>mask)flags|=1n;
  }
  return [observe.has(op)?a:r,flags];
}
const setLane=(v,x,bits,offset)=>{const m=((1n<<BigInt(bits))-1n)<<BigInt(offset);return (v&~m)|(x<<BigInt(offset));};
const baseFlags=c=>c?"mov $0,%r10d; cmp $1,%r10d":"cmp %r10d,%r10d";

for (const op of ["add","or","and","sub","xor","cmp","test","inc","dec"]) test(op+": 8/16-bit register lanes, source preservation and defined flags",async()=>{
  const out=[],body=[];
  for(const [bits,dst,src,off,phys,sphys] of [[8,"%ah","%bl",8,"%rax","%rbx"],[8,"%r8b","%r9b",0,"%r8","%r9"],
                                                [16,"%ax","%bx",0,"%rax","%rbx"],[16,"%r8w","%r9w",0,"%r8","%r9"]]){
    const sign=1n<<BigInt(bits-1),mask=sign*2n-1n;
    for(const [index,[a,source]] of [[0n,1n],[mask,1n],[sign-1n,1n],[sign,mask],[0xfn,0x10n],[mask,mask],[0n,0n]].entries()){
      const one=op==="inc"||op==="dec",carry=index%2;
      const [y,flags]=answer(op,bits,a,one?1n:source,carry),known=logical.has(op)?0x8c5:0x8d5;
      const dword=setLane(base,a,bits,off),sword=setLane(other,source,bits,0),at=8*out.length;
      out.push(setLane(base,y,bits,off),sword,flags);
      body.push(`movabs $${hx(dword)},${phys}; movabs $${hx(sword)},${sphys}; ${baseFlags(carry)}
        ${op}${bits===8?"b":"w"} ${one?"":src+","}${dst}; mov ${phys},out+${at}(%rip); mov ${sphys},out+${at+8}(%rip)
        ${output(0)}; and $${known},%r11d; mov %r11,out+${at+16}(%rip)`);
    }
  }
  const n=8*out.length,r=await compare(assemble(guest(body.join("\n")+"\n"+output(n)+"; "+ok,`.bss\nout: .zero ${n}`)));
  assert.equal(r.status,37);assert.deepEqual(rows(Buffer.concat(r.output[0])),out);
});

test("accumulator, group 80/81/83 and F6/F7 TEST use the exact encoded immediate",async()=>{
  const body=[],want=[],ops=["add","or","adc","sbb","and","sub","xor","cmp","test"];
  for(const [i,op] of ops.entries())for(const bits of [8,16]){
    const acc=op==="test"?0xa8+(bits===16):8*i+4+(bits===16);
    const full=bits===8?0x80n:0xf000n,mask=(1n<<BigInt(bits))-1n;
    // All-ones would make an absent OR immediate (or wrong 83 sign extension) invisible.
    const a=op==="or"?(bits===8?0x05n:0x1241n):mask;
    const aop=op==="adc"?"add":op==="sbb"?"sub":op; // CF=0 at entry
    const forms=[[bits===8?[acc,0x80]:[0x66,acc,0,0xf0],full],
      [bits===8?[op==="test"?0xf6:0x80,0xc0+(op==="test"?0:8*i),0x80]:
        [0x66,op==="test"?0xf7:0x81,0xc0+(op==="test"?0:8*i),0,0xf0],full]];
    if(bits===16&&op!=="test")forms.push([[0x66,0x83,0xc0+8*i,0x80],0xff80n]);
    for(const [encoded,v] of forms){
      const [y,flags]=answer(aop,bits,a,v,0),at=8*want.length;
      want.push(setLane(base,y,bits,0),flags);
      body.push(`movabs $${hx(setLane(base,a,bits,0))},%rax; cmp %r10d,%r10d
        .byte ${encoded}; mov %rax,out+${at}(%rip); ${output(0)}
        and $${logical.has(op)?0x8c5:0x8d5},%r11d; mov %r11,out+${at+8}(%rip)`);
    }
  }
  const n=8*want.length,r=await compare(assemble(guest(body.join("\n")+"\n"+output(n)+"; "+ok,`.bss\nout: .zero ${n}`)));
  assert.equal(r.status,37);assert.deepEqual(rows(Buffer.concat(r.output[0])),want);
});

test("read-only word sources, CMP and TEST need no write; modifying a complete word changes only those two bytes",async()=>{
  const f=assemble(guest(`lea cell(%rip),%r9; mov $2,%ecx; movabs $0xfeed01909900ffff,%r8
    andw -6(%r9,%rcx,2),%r8w; cmpw $0x35ce,cell-2(%rip); jne fail; testw %r8w,cell-2(%rip); je fail
    orw %r8w,cell(%rip); mov %r8,out+8(%rip); ${output(16)}; ${ok}; fail: mov $91,%edi; ${halt}`,
    '.data\nout: .byte 0x63,0x64; .word 0x35ce\ncell: .word 0x0201; .byte 0x65,0x66\n.zero 8'));
  const r=await compare(f);assert.equal(r.status,37);const out=Buffer.concat(r.output[0]);
  assert.deepEqual([...out.subarray(0,8)],[0x63,0x64,0xce,0x35,0xcf,0x37,0x65,0x66]);
  assert.equal(out.readBigUInt64LE(8),0xfeed0190990035cen);
  const g=assemble(guest(`mov $3,%eax; cmpw $5,cell(%rip); jne bad; testb %al,cell(%rip); je bad
    subw cell(%rip),%ax; cmp $0xfffe,%eax; jne bad; ${ok}; bad: mov $91,%edi; ${halt}`,'.data\ncell: .word 5'),layout(0x403ffe,4));
  assert.equal((await compare(g)).status,37);
});

test("one-byte short, read-only and undeclared-read spans never retire a narrow RMW",async()=>{
  for(const [flags,size] of [[4,2],[6,1],[2,2]]){
    const va=0x404000-size,data=".data\ncell: .byte 0xa5"+(size===2?",0x5a":"");
    const f=assemble(guest(`lea cell(%rip),%r9; mov $0x7fffffff,%r10d; add $1,%r10d
      subw $-1,(%r9); mov $73,%r13d; ${ok}`,data),layout(va,flags));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);
    if(flags===2)assert.equal(n.status,37);else assert.equal(n.signal,"SIGSEGV");
    const e=(await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,[["flags",16],["after",13]]),
      {io:{write(){assert.fail();}}})).instance.exports;
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.after.value,0n);assert.equal(e.flags.value&0x8d5n,0x894n);
    assert.deepEqual([...new Uint8Array(e.memory.buffer,va-0x401000,size)],size===2?[0xa5,0x5a]:[0xa5]);
  }
});

test("bare REX changes identical FE C4 from AH to SPL without disturbing the other register",async()=>{
  const before=0x61abcdef89327f55n;
  for(const rex of [false,true]){
    const f=assemble(guest(`mov %rsp,%r15; lea -512(%rsp),%rsp; and $-256,%rsp; add $49,%rsp
      mov %rsp,%r12; movabs $${hx(before)},%rax; .byte ${rex?"0x40,":""}0xfe,0xc4
      mov %rax,out(%rip); mov %rsp,%r13; sub %r12,%r13; mov %r13,out+8(%rip)
      mov %r15,%rsp; ${output(16)}; ${ok}`,'.data\nout: .zero 16'));
    const r=await compare(f);assert.equal(r.status,37);
    assert.deepEqual(rows(Buffer.concat(r.output[0])),[rex?before:before+256n,rex?1n:0n]);
  }
});
