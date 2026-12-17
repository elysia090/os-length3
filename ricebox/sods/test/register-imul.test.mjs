import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const ok="mov $37,%edi; "+halt, W=BigInt.asUintN, S=BigInt.asIntN;
const ext={16:["w","%r10w","%r9w"],32:["l","%r10d","%r9d"],64:["q","%r10","%r9"]};
const hex=x=>"0x"+W(64,x).toString(16);
const publish=n=>`mov $1,%edi; lea result(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(i*8));

for(const bits of [16,32,64]) test(`dynamic ${bits}-bit IMUL agrees with signed BigInt and Linux on exact fit, overflow and alias`,async()=>{
  const cp=1n<<BigInt(bits-1), min=-cp,max=cp-1n, [suffix,d,s]=ext[bits];
  const pairs=[[0n,min],[min,0n],[min,1n],[min,-1n],[-1n,min],[max,1n],[max,-1n],[max,2n],
    [max/3n,3n],[max/3n+1n,3n],[min/3n,3n],[min/3n-1n,3n],[-7n,-5n],[7n,-5n],[-1n,-1n]];
  if(bits===64)pairs.push([0x7fffffffn,-0x80000000n],[0x80000000n,-0x80000000n],
    [0x7fffffffn,-0x80000001n],[0xffffffffn,0xffffffffn],[0x100000001n,0xffffffffn],
    [0x100000000n,-0x80000000n],[0x100000001n,-0x80000000n],[0x7fffffff00000001n,0x7fffffffn],
    [-0x7fffffff00000001n,0x100000003n],[-0x100000003n,-0x100000005n],
    [0x12345678abcdef01n,-0x12345678543210ffn],[-0x4000000000000000n,-2n],[min,min]);
  const rows=pairs.map(([a,c])=>[a,c,false]);rows.push([13n,13n,true],[max,max,true]);
  const code=[], expected=[];
  for(const [i,[a,c,alias]] of rows.entries()) {
    const rawA=W(64,(0xabcdbeef12340000n & ~((1n<<BigInt(bits))-1n))|W(bits,a));
    const rawB=W(64,(0x7182beefedcb0000n & ~((1n<<BigInt(bits))-1n))|W(bits,c));
    const exact=S(bits,a)*S(bits,c), fits=S(bits,exact)===exact, low=W(bits,exact);
    const result=bits===16?(rawA&~0xffffn)|low:low;
    code.push(`movabs $${hex(rawA)},%r10; movabs $${hex(rawB)},%r9; imul${suffix} ${alias?d:s},${d}
      mov %r10,result+${24*i}(%rip); mov %r9,result+${24*i+8}(%rip); ${publish(0)}
      and $0x801,%r11d; mov %r11,result+${24*i+16}(%rip)`);
    expected.push(result,rawB,fits?0n:0x801n);
  }
  const n=rows.length*24,f=assemble(guest(code.join("\n")+"\n"+publish(n)+"; "+ok,`.data\nresult: .zero ${n}`));
  const r=await compare(f);assert.equal(r.status,37);assert.deepEqual(words(Buffer.concat(r.output[0])),expected);
});

test("memory operands are signed, EA includes FS and the old destination, and a distinct source remains untouched",async()=>{
  const f=assemble(guest(`lea slot+1(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
    mov $2,%r9d; mov $1,%r10d; imulq %fs:-6(%r10,%r9,2),%r10; mov %r10,result(%rip)
    movabs $0x876543219abc0005,%r10; imulw slot+8(%rip),%r10w; mov %r10,result+8(%rip)
    movabs $0xdeadbeef00000005,%r10; imull slot+10(%rip),%r10d; mov %r10,result+16(%rip)
    ${publish(24)}; ${ok}`,'.data\nslot: .quad -0x100000001\n.short -16001\n.long -456789\nresult: .zero 24'));
  const r=await compare(f);assert.equal(r.status,37);assert.deepEqual(words(Buffer.concat(r.output[0])),
    [W(64,-0x100000001n),0x876543219abc0000n|W(16,-16001n*5n),W(32,-456789n*5n)]);
});

const layout=(addr,flags)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${flags}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :t . = ${addr}; .data : { *(.data) } :d }`;
test("even a zero factor must read the full memory input before any GPR/flags change",async()=>{
  for(const bits of [16,32,64])for(const perm of [0,4]){
    const bytes=bits/8, size=perm?bytes-1:bytes, va=0x404000-size, [suffix,d]=ext[bits];
    const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; lea first(%rip),%r9; mov $0,%r10d
      imul${suffix} (%r9),${d}; mov $1,%r14d; ${ok}`,`.data\nfirst: .fill ${size},1,0x61`),layout(va,perm));
    assert.equal(native(f).signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,
      [["after",14],["dst",10],["src",9],["flags",16]]),{io:{write(){assert.fail();}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual([e.after.value,e.dst.value,e.src.value,e.flags.value&0x8d5n],[0n,0n,BigInt(va),0x894n]);
    assert.deepEqual(Buffer.from(e.memory.buffer,va-0x401000,size),Buffer.alloc(size,0x61));
  }
});

test("LOCK cannot turn register-destination IMUL into an atomic update, and an unselected encoding is harmless",async()=>{
  for(const skip of [false,true]) {
    const f=assemble(guest(`mov $${skip?0:1},%edi; test %edi,%edi; je done;
      .byte 0xf0,0x48,0x0f,0xaf,0xc3; done: ${ok}`)),n=native(f);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
    if(skip){assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);}
    else{assert.equal(n.signal,"SIGILL");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);}
  }
});

test("16-bit destination invalidates only its own full-width indirect target",async()=>{
  const layout=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x400100; .text : { *(.text) } :t
      . = 0x401100; .first : { *(.first) } :t . = 0x402200; .second : { *(.second) } :t }`;
  const landings=`.section .first,"ax"; first: ${ok}
    .section .second,"ax"; second: mov $73,%edi; ${halt}`;
  for (const [dst,status] of [["%ax",73],["%cx",37]]) {
    const f=assemble(guest(`lea first(%rip),%rax; mov $1,%ecx; mov $2,%edx;
      imulw %dx,${dst}; jmp *%rax`,landings),layout);
    assert.equal(native(f).status,status);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
    if(dst==="%ax") assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError); // unresolved, not stale first
    else assert.equal(startWitness(e,1,0,1),37);
  }
});
