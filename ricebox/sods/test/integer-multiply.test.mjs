import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";
import { run } from "../src/index.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37="mov $37,%edi; "+halt;
const put=(name,len)=>`mov $1,%edi; lea ${name}(%rip),%rsi; mov $${len},%edx; mov $1,%eax; syscall`;
const unsigned=v=>BigInt.asUintN(64,v);
const hex=v=>"0x"+unsigned(v).toString(16);
const poison=0xabcd9876543210fen;
const suffix={16:"w",32:"l",64:"q"}, regs={16:["%r9w","%r10w"],32:["%r9d","%r10d"],64:["%r9","%r10"]};

for(const bits of [16,32,64]) test(`immediate IMUL ${bits}: exact signed-product boundaries, CF/OF, destination width`,async()=>{
  const min=-(1n<<BigInt(bits-1)),max=-min-1n,mask=max-min;
  const constants=[0n,1n,-1n,2n,-3n,127n,-128n,129n,-257n,
    bits===16?-32768n:-2147483648n,bits===16?32767n:0x41c64e6dn];
  let body=""; const want=[];
  for(const c of constants) {
    const around=c===0n?[]:[min/c,max/c].flatMap(n=>[n-1n,n,n+1n]);
    for(const a of new Set([min,min+1n,-1n,0n,1n,max-1n,max,...around])) {
      if(a<min||a>max) continue;
      const i=want.length*8;
      const src=(poison&~mask)|(a&mask), prod=a*c;
      body+=`movabs $${hex(src)},%r9; movabs $${hex(poison)},%r10
        mov $0x80000000,%ebx; sub $1,%ebx
        imul${suffix[bits]} $${c},${regs[bits][0]},${regs[bits][1]}
        mov $39,%eax; syscall; and $0x801,%r11d
        mov %r10,result+${i}(%rip); mov %r11,result+${i+8}(%rip)\n`;
      want.push((bits===16?poison&~mask:0n)|(prod&mask),prod<min||prod>max?0x801n:0n);
    }
  }
  const bytes=want.length*8;
  const f=assemble(guest(body+put("result",bytes)+"; "+exit37,`.bss\nresult: .zero ${bytes}`));
  const a=await compare(f); assert.equal(a.status,37);
  const out=Buffer.concat(a.output[0]); assert.equal(out.length,bytes);
  assert.deepEqual(want.map((_,i)=>out.readBigUInt64LE(i*8)),want);
});

test("memory source uses one exact signed span, the full RIP-relative instruction length and FS/SIB",async()=>{
  const f=assemble(guest(`lea at(%rip),%rsi; mov $0x1002,%edi; mov $158,%eax; syscall
    mov $2,%r9d; mov $-7,%r8; movabs $${hex(poison)},%r10
    imulw $-257,%fs:3(%r8,%r9,2),%r10w; mov %r10,out(%rip)
    imull $0x12345,at+2(%rip),%r10d; mov %r10,out+8(%rip)
    imulq $-1,at+6(%rip),%r10; mov %r10,out+16(%rip)
    .byte 0x66,0x4d,0x69,0xca; .long -2
    mov %r9,out+24(%rip); ${put("out",32)}; ${exit37}`,
    ".data\nat: .word -5; .long -7; .quad -9\nout: .zero 32"));
  const a=await compare(f); assert.equal(a.status,37);
  const out=Buffer.concat(a.output[0]);assert.deepEqual([0,8,16,24].map(i=>out.readBigUInt64LE(i)),
    [(poison&~65535n)|1285n,BigInt.asUintN(32,-7n*0x12345n),9n,unsigned(-18n)]);
});

test("even multiplication by zero reads its full operand; a failed read commits neither destination nor flags",async()=>{
  for(const bytes of [2,4,8]) for(const ok of [false,true]) {
    const size=ok?bytes:bytes-1;
    const f=assemble(guest(`movabs $${hex(poison)},%r10; mov $0x80000000,%ebx; sub $1,%ebx;
      mov $39,%eax; syscall; mov %r11,%r12
      imul${suffix[8*bytes]} $0,edge(%rip),${regs[8*bytes][1]}; ${exit37}`,
      `.section .edge,"a",@progbits\nedge: .fill ${size},1,0xad`),`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(4); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :t . = 0x${(0x404000-size).toString(16)}; .edge : { *(.edge) } :d }`);
    if(ok){const a=await compare(f); assert.equal(a.status,37); continue;}
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV");
    const bytesWithWitness=observeGlobals(translate(f.elf).bytes,[["dst",10],["flags",16],["before",12]]);
    const {instance:{exports:e}}=await WebAssembly.instantiate(bytesWithWitness,{io:{write(){assert.fail("no transport");}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(unsigned(e.dst.value),poison); assert.equal(e.flags.value,e.before.value);
  }
});

test("signed multiplication does not imply signed division support",async()=>{
  for(const form of ["idivw %r9w","idivl %r9d","idivq %r9"]) {
    const f=assemble(guest(`xor %edx,%edx;mov $6,%eax;mov $3,%r9d; ${form}; ${exit37}`));
    const n=spawnSync(f.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.status,37);
    await assert.rejects(run(translate(f.elf).bytes,()=>assert.fail("no transport")),WebAssembly.RuntimeError);
  }
});
