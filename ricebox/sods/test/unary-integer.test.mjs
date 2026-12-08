import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const dirty=0x2b80a4f715c9d36en;
const exit37="mov $37,%edi; "+halt;
function negFlags(x,bits) {
  const y=BigInt.asUintN(bits,-x), sign=1n<<BigInt(bits-1);
  const even=(Number(y&255n).toString(2).split("1").length-1)%2===0;
  return BigInt(Number(x!==0n) | Number(even)<<2 | Number((x^y)&16n) |
    Number(y===0n)<<6 | Number(Boolean(y&sign))<<7 | Number(x===sign)<<11);
}
test("NEG and NOT: every width, partial registers, carry and signed minimum",async()=>{
  const samples=[],lines=["mov %rsp,%r15"];
  const operands=[["%al","%rax",8,0],["%ah","%rax",8,8],["%spl","%rsp",8,0],
    ["%r8b","%r8",8,0],["%r9w","%r9",16,0],["%ebx","%rbx",32,0],["%r12","%r12",64,0]];
  for(const [reg,gpr,bits,shift] of operands) {
    const mask=(1n<<BigInt(bits))-1n, sign=1n<<BigInt(bits-1);
    for(const op of ["neg","not"]) for(const x of [0n,1n,0x10n,sign-1n,sign,mask]) {
      const i=samples.length, placed=mask<<BigInt(shift);
      const start=(dirty & ~placed)|(x<<BigInt(shift));
      const low=BigInt.asUintN(bits,op==="neg"?-x:~x);
      const end=bits===32?low:(start&~placed)|(low<<BigInt(shift));
      const carry=i%2, preset=carry ? 0x95n : 0x894n;
      samples.push([start,end,op==="neg"?negFlags(x,bits):preset,op+" "+reg]);
      lines.push(`movabs $0x${start.toString(16)},${gpr}
        ${carry?"mov $0,%r13d; cmp $1,%r13d":"mov $0x7fffffff,%r13d; add $1,%r13d"}
        ${op} ${reg}; mov ${gpr},result+${16*i}(%rip); mov %r15,%rsp
        mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
        mov %r11,%r10; and $0x8d5,%r10d; mov %r10,result+${16*i+8}(%rip)`);
    }
  }
  lines.push(`mov $1,%edi; lea result(%rip),%rsi; mov $${samples.length*16},%edx; mov $1,%eax
    syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),`.bss\nresult: .skip ${samples.length*16}`)));
  assert.equal(a.status,37);
  const bytes=Buffer.concat(a.output[0]);
  for(const [i,[,result,flags,why]] of samples.entries())
    assert.deepEqual([bytes.readBigUInt64LE(16*i),bytes.readBigUInt64LE(16*i+8)],[result,flags],why);
});

test("unary RMW writes exactly the selected bytes and preserves neighboring bytes",async()=>{
  const widths=[8,16,32,64], suffix=["b","w","l","q"], expected=[], lines=[];
  for(const op of ["neg","not"]) for(const [k,bits] of widths.entries()) {
    const i=expected.length, mask=(1n<<BigInt(bits))-1n, old=dirty&mask;
    expected.push((dirty&~mask)|BigInt.asUintN(bits,op==="neg"?-old:~old));
    lines.push(`lea cells+${i*24+5}(%rip),%r13; mov $2,%r12d
      ${op}${suffix[k]} -1(%r13,%r12,2)`); // 5 - 1 + 4 = 8
  }
  lines.push(`mov $1,%edi; lea cells(%rip),%rsi; mov $${expected.length*24},%edx; mov $1,%eax
    syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),
    `.data\ncells:\n.rept ${expected.length}\n.quad 0xffff,0x${dirty.toString(16)},0xeeee\n.endr`)));
  assert.equal(a.status,37);
  const bytes=Buffer.concat(a.output[0]);
  for(const [i,value] of expected.entries())
    assert.deepEqual([0,8,16].map(k=>bytes.readBigUInt64LE(i*24+k)),[0xffffn,value,0xeeeen]);
});
test("even NOT or NEG of zero requires full read/write permission before changing guest state",async()=>{
  for(const [op,flags,va,size] of [["notq",4,0x403ff8,8],["negq",6,0x403ffc,4],
                                  ["notq",6,0x403ffc,4],["negq",4,0x403ff8,8]]) {
    const layout=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${flags}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${va}; .data : { *(.data) } :data }`;
    const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; lea cell(%rip),%r9; ${op} (%r9)
      mov $37,%r13d; ud2`,`.data\ncell: .zero ${size}`),layout);
    const n=spawnSync(f.file,[],{timeout:1000});
    assert.ifError(n.error); assert.equal(n.signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["flags",16],["after",13]]),
      {io:{write(){assert.fail("unexpected write");}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.flags.value & 0x8d5n,0x894n); assert.equal(e.after.value,0n);
    assert.deepEqual(Buffer.from(e.memory.buffer,va-0x401000,size), Buffer.alloc(size));
  }
});
test("an AH write invalidates a prior RAX jump witness, not another register's",async()=>{
  for(const reg of ["%rax","%r8"]) {
    const f=assemble(guest(`lea target(%rip),${reg}; notb %ah; jmp *${reg}
      target: ${exit37}`));
    if(reg==="%r8") assert.equal((await compare(f)).status,37);
    else {
      const n=spawnSync(f.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.signal,"SIGSEGV");
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
        {io:{write(){assert.fail("unexpected write");}}});
      assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    }
  }
});
