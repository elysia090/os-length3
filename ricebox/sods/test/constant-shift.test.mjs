import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37 = "mov $37,%edi; " + halt, dirty = 0x2bf77fef6749876an;
const suffix = {8:"b",16:"w",32:"l",64:"q"};
function shiftOracle(op, bits, raw, x, baseline) {
  const count = raw % (bits === 64 ? 64 : 32);
  if (!count) return [x, baseline, 0x8d5n];
  const c = BigInt(count), sign = 1n << BigInt(bits - 1);
  const y = BigInt.asUintN(bits, op === "shl" ? x << c : op === "shr" ? x >> c : BigInt.asIntN(bits,x) >> c);
  const parity = (Number(y & 255n).toString(2).split("1").length - 1) % 2 === 0;
  let known = 0xc4n, f = (parity ? 4n : 0n) | (y === 0n ? 64n : 0n) | (y & sign ? 128n : 0n);
  if (op === "sar" || count < bits) {
    known |= 1n;
    const last = op === "shl" ? bits - count : Math.min(count,bits) - 1;
    f |= (x >> BigInt(last)) & 1n;
  }
  if (count === 1) {
    known |= 0x800n;
    if ((op === "shl" && ((x ^ y) & sign)) || (op === "shr" && (x & sign))) f |= 0x800n;
  }
  return [y, f, known];
}

for (const op of ["shl","shr","sar"]) test(op+": register results and architecturally defined flags at every width",async()=>{
  const lanes = [[8,"%ah","%rax",8],[8,"%spl","%rsp",0],[16,"%r9w","%r9",0],
                [32,"%r10d","%r10",0],[64,"%rbx","%rbx",0]];
  const lines = ["mov %rsp,%r15"], expected = [];
  for (const [bits, reg, phys, offset] of lanes) {
    const wordMask=(1n<<BigInt(bits))-1n, place=wordMask<<BigInt(offset), sign=1n<<BigInt(bits-1);
    for(const [i,raw] of [0,1,2,bits-1,bits,bits+1,32,63,64,255].entries()) {
      for (const x of [1n|(sign>>1n), sign|(wordMask>>2n)]) {
        const negative=Boolean(x&sign);
        const baseline=negative ? 0x95n : 0x894n;
        const [y,flags,known]=shiftOracle(op,bits,raw,x,baseline);
        const start=(dirty&~place)|(x<<BigInt(offset));
        const end=bits===32 ? y : (start&~place)|(y<<BigInt(offset));
        const arg=i===1 ? "" : "$"+raw+",";
        const at=16*expected.length; expected.push([end,flags]);
        lines.push(`movabs $0x${start.toString(16)},${phys}
          ${negative?"mov $0,%r13d; cmp $1,%r13d":"mov $0x7fffffff,%r13d; add $1,%r13d"}
          ${op}${suffix[bits]} ${arg}${reg}; mov ${phys},out+${at}(%rip); mov %r15,%rsp
          mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
          mov %r11,%r10; and $${known},%r10d; mov %r10,out+${at+8}(%rip)`);
      }
    }
  }
  const size=16*expected.length;
  lines.push(`mov $1,%edi; lea out(%rip),%rsi; mov $${size},%edx; mov $1,%eax; syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),`.bss\nout: .skip ${size}`)));
  assert.equal(a.status,37); const bytes=Buffer.concat(a.output[0]);
  for(const [n,row] of expected.entries())
    assert.deepEqual([bytes.readBigUInt64LE(16*n),bytes.readBigUInt64LE(16*n+8)],row,op+" case "+n);
});

test("shift RMW checks a whole operand once and changes no neighboring bytes",async()=>{
  const rows=[], lines=[];
  for (const op of ["shl","shr","sar"]) for (const bits of [8,16,32,64]) {
    const at=24*rows.length, mask=(1n<<BigInt(bits))-1n, x=dirty&mask;
    const [result]=shiftOracle(op,bits,3,x,0n);
    rows.push((dirty&~mask)|result);
    // Use a RIP-relative immediate and a dynamic SIB, then a zero count.
    const dst=rows.length%2 ? `cells+${at+8}(%rip)` : "-1(%r13,%r12,2)";
    lines.push(`lea cells+${at+5}(%rip),%r13; mov $2,%r12d
      ${op}${suffix[bits]} $3,${dst}; ${op}${suffix[bits]} $0,${dst}`);
  }
  lines.push(`mov $1,%edi; lea cells(%rip),%rsi; mov $${rows.length*24},%edx; mov $1,%eax; syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),`.data\ncells:\n.rept ${rows.length}\n.quad 0xffff,0x${dirty.toString(16)},0xeeee\n.endr`)));
  const output=Buffer.concat(a.output[0]);
  for(const [i,value] of rows.entries())
    assert.deepEqual([0,8,16].map(k=>output.readBigUInt64LE(i*24+k)),[0xffffn,value,0xeeeen]);
});

test("even a masked-to-zero memory shift faults before flags or any bytes change",async()=>{
  for(const [op,raw,flags,va,size] of [["shl",64,4,0x403ff8,8],["shr",0,6,0x403ffc,4],
                                      ["sar",1,6,0x403ffc,4],["shl",3,4,0x403ff8,8]]) {
    const ld=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${flags}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${va}; .data : { *(.data) } :data }`;
    const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; lea cell(%rip),%r9
      ${op}q $${raw},(%r9); mov $37,%r13d; ud2`,`.data\ncell: .fill ${size},1,0xa5`),ld);
    const n=spawnSync(f.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["flags",16],["after",13]]),{io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.flags.value & 0x8d5n,0x894n); assert.equal(e.after.value,0n);
    assert.deepEqual(Buffer.from(e.memory.buffer,va-0x401000,size),Buffer.alloc(size,0xa5));
  }
});

test("a zero constant shift leaves a full-width JMP definition valid; CL and rotate remain unsupported",async()=>{
  assert.equal((await compare(assemble(guest(`lea done(%rip),%r8; shrq $0,%r8; jmp *%r8; ud2; done: ${exit37}`)))).status,37);
  for(const op of ["shr %cl,%r8","rolq $1,%r8","rcrq $1,%r8"]) {
    const f=assemble(guest(`mov $7,%r8d; mov $1,%ecx; ${op}; ${exit37}`));
    const host=spawnSync(f.file,[],{timeout:1000}); assert.ifError(host.error); assert.equal(host.status,37);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
      {io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  }
});

test("register JMP distinguishes dword zero-extension and the exact changed byte",async()=>{
  const layout=`ENTRY(_start) PHDRS { code PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :code
      . = 0x403100; .first : { *(.first) } :code . = 0x406200; .other : { *(.other) } :code }`;
  const targets=`.section .first,"ax"; first: ${exit37}
    .section .other,"ax"; other: mov $73,%edi; ${halt}`;
  for(const [address,op,expected] of [
    ["first+0x100000000","shrl $32,%eax",37], // old RAX unmapped; its low dword is a legal target
    ["first","shlb $1,%ch",37],["first","shlb $32,%ah",37],
    ["first","shlb $1,%ah",73],               // 0x403100 -> 0x406200, not the old target
  ]) {
    const f=assemble(guest(`movabs $${address},%rax; ${op}; jmp *%rax`,targets),layout);
    if (expected===37) assert.equal((await compare(f)).status,37);
    else {
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,73);
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
        {io:{write(){assert.fail("unexpected I/O");}}});
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError); // arithmetic destination is unproved
    }
  }
});
