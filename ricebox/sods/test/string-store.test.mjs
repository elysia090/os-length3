import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const widthSuffix = ["b","w","l","q"];
const mixed = 0xa1b2c3d4e5f60718n, mask64 = (1n << 64n) - 1n;
test("STOS and REP STOS agree on bytes, pointers, counts, accumulator and flags", async () => {
  const samples = [], instructions = [], stride = 96;
  for (let shift = 0; shift < 4; ++shift) {
    const width = 1 << shift, bits = 8n * BigInt(width), mask = (1n << bits) - 1n;
    const uniform = (mixed & (mask64 ^ mask)) | (0xa5a5a5a5a5a5a5a5n & mask);
    for (const backward of [false,true])
      for (const [rep,count,pattern] of [[false,0,mixed],[false,9,uniform],
        [true,0,mixed],[true,1,mixed],[true,3,mixed],[true,3,uniform]]) {
        const i = samples.length, at = stride * i, start = 9 + (backward ? 2*width : 0);
        samples.push({width, backward, rep, count, pattern, start});
        instructions.push(`lea records+${at+start}(%rip),%rdi
          mov $${count},%ecx; movabs $0x${pattern.toString(16)},%rax
          mov $0x7fffffff,%ebx; add $1,%ebx; ${backward?"std":"cld"}
          ${rep?"rep ":""}stos${widthSuffix[shift]}
          mov %rcx,records+${at+64}(%rip); mov %rax,records+${at+72}(%rip); mov %rdi,%r8
          mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
          mov %r11,%r9; and $0xcd5,%r9d; mov %r9,records+${at+80}(%rip)
          lea records+${at}(%rip),%r10; sub %r10,%r8; mov %r8,records+${at+88}(%rip)`);
      }
  }
  instructions.push(`cld; mov $1,%eax; mov $1,%edi; lea records(%rip),%rsi
    mov $${stride*samples.length},%edx; syscall; mov $37,%edi; ${halt}`);
  const f = assemble(guest(instructions.join("\n"),
    `.data\nrecords: .fill ${stride*samples.length},1,0x6f`));
  const answer = await compare(f);
  assert.equal(answer.status, 37);
  const output = Buffer.concat(answer.output[0]);
  assert.equal(output.length, stride*samples.length);
  for (const [i,{width,backward,rep,count,pattern,start}] of samples.entries()) {
    const bytes = Buffer.alloc(64,0x6f), n = rep ? count : 1, delta = backward ? -width : width;
    for (let k=0;k<n;++k) for (let j=0;j<width;++j)
      bytes[start+k*delta+j] = Number((pattern >> (8n*BigInt(j))) & 255n);
    const at = i*stride;
    assert.deepEqual(output.subarray(at,at+64), bytes);
    assert.deepEqual([64,72,80,88].map(k => output.readBigUInt64LE(at+k)),
      [BigInt(rep ? 0 : count), pattern, BigInt(0x894 | (backward ? 0x400 : 0)),
        BigInt(start+n*delta)]);
  }
});

function mapping(regions) {
  const ph = regions.map(([,,flags],i) => `r${i} PT_LOAD FLAGS(${flags});`).join("\n");
  const sections = regions.map(([va],i) =>
    `. = ${va}; .r${i} : { *(.r${i}) } :r${i}`).join("\n");
  const data = regions.map(([,size],i) => `.section .r${i},"aw",@progbits\n.fill ${size},1,0x6f`).join("\n");
  return {script:`ENTRY(_start) PHDRS { code PT_LOAD FLAGS(5); ${ph} }
    SECTIONS { . = 0x401000; .text : { *(.text) } :code ${sections} }`, data};
}
async function observe({backward=false, rep=true, count=4n, start, regions, nativeFault,
                        completed, fault, pattern=mixed}) {
  const {script,data} = mapping(regions);
  const f = assemble(guest(`movabs $0x${start.toString(16)},%rdi
    movabs $0x${count.toString(16)},%rcx; movabs $0x${pattern.toString(16)},%rax
    mov $0x7fffffff,%ebx; add $1,%ebx; ${backward?"std":"cld"}; ${rep?"rep ":""}stosq
    mov $37,%r15d; ud2`, data),script);
  // UD2 independently distinguishes completed x86 execution from a store fault,
  // without overwriting the guest register bank to prepare an exit syscall.
  const native = spawnSync(f.file,[],{timeout:1000});
  assert.ifError(native.error);
  assert.equal(native.signal, nativeFault ? "SIGSEGV" : "SIGILL");
  const {bytes} = translate(f.elf);
  const visible = observeGlobals(bytes,[["rax",0],["rcx",1],["rdi",7],["after",15],["flags",16]]);
  const {instance:{exports:e}} = await WebAssembly.instantiate(visible,
    {io:{write(){ assert.fail("store fixture has no output"); }}});
  new DataView(e.memory.buffer).setUint32(e.lengths.value,0,true);
  // A zero-progress REP loop must fail, not hang the test process. A VM
  // deadline is a different error from the guest trap expected here.
  const run = () => startWitness(e, 1,0,1);
  assert.throws(()=>runInNewContext("run()", {run}, {timeout:1500}), WebAssembly.RuntimeError);
  const unsigned = x => BigInt.asUintN(64,x);
  assert.equal(unsigned(e.rax.value), pattern);
  assert.equal(e.after.value, fault ? 0n : 37n);
  assert.equal(unsigned(e.rdi.value), unsigned(start + BigInt(completed*(backward?-8:8))));
  assert.equal(unsigned(e.rcx.value), rep ? count-BigInt(completed) : count);
  assert.equal(Number(e.flags.value & 0xcd5n),0x894 | (backward?0x400:0));
  for (const [va,size] of regions) {
    const expected = Buffer.alloc(size,0x6f);
    for (let k=0;k<completed;++k) {
      const at = Number(start)+k*(backward?-8:8)-va;
      if (at>=0 && at+8<=size) expected.writeBigUInt64LE(pattern,at);
    }
    const actual = Buffer.from(e.memory.buffer, va-0x401000, size);
    assert.deepEqual(actual,expected);
  }
  if (fault && rep) assert.ok(unsigned(e.rcx.value) > 0n);
}

test("REP validates one whole element, retaining only the preceding completed prefix", async () => {
  for (const [backward,start,va] of [[false,0x403ff0n,0x403ff0],[true,0x403008n,0x403000]]) {
    for (const pattern of [mixed,0n]) await observe({backward,start,count:mask64,
      regions:[[va,16,6]],nativeFault:true,completed:2,fault:true,pattern});
  }
  // Four accessible bytes before a real unmapped page are not half a STOSQ.
  for (const rep of [true,false]) await observe({rep,start:0x403ffcn,
    regions:[[0x403ffc,4,6]],nativeFault:true,completed:0,fault:true});
  // A noncanonical RDI is legal when no iteration will run; CLD/STD still apply.
  for (const backward of [true,false]) await observe({backward,start:1n << 57n,count:0n,
    regions:[[0x403000,8,6]],nativeFault:false,completed:0,fault:false});
});
// A count of UINT64_MAX also has all 32 low bits set, so comparing only
// those bits would still admit both elements. Zero and one distinguish it.
for (const [backward,count,start,va] of [
  [false, 0x100000000n, 0x403ff0n, 0x403ff0],
  [true,  0x100000001n, 0x403008n, 0x403000],
]) {
  test(`REP bounds the span by full RCX=0x${count.toString(16)}, DF=${Number(backward)}`, async () => {
    await observe({backward,count,start,regions:[[va,16,6]],nativeFault:true,completed:2,fault:true});
  });
}
test("REP joins writable spans, checks only PF_W, and stops precisely at a read-only span", async () => {
  for (const [backward,start] of [[false,0x403ff0n],[true,0x404008n]]) {
    await observe({backward,start,regions:[[0x403ff0,16,2],[0x404000,16,2]],
      nativeFault:false,completed:4,fault:false});
  }
  await observe({start:0x403ff0n,regions:[[0x403ff0,16,6],[0x404000,16,4]],
    nativeFault:true,completed:2,fault:true});
  await observe({backward:true,start:0x404008n,regions:[[0x403ff0,16,4],[0x404000,16,6]],
    nativeFault:true,completed:2,fault:true});
});
test("32-bit address-size STOS is not treated as a 64-bit-address store", async () => {
  const {script,data} = mapping([[0x403000,8,6]]);
  const f = assemble(guest(`movabs $0x100403000,%rdi; movabs $0x100000001,%rcx
    mov $37,%eax; addr32 rep stosq
    mov 0x403000,%edi; ${halt}`,data),script);
  const native = spawnSync(f.file,[],{timeout:1000});
  assert.ifError(native.error);
  assert.equal(native.status,37);
  const visible = observeGlobals(translate(f.elf).bytes,[["count",1],["index",7]]);
  const {instance:{exports:e}} = await WebAssembly.instantiate(visible,
    {io:{write(){assert.fail("no guest output");}}});
  assert.throws(()=>startWitness(e, 1,0,1), WebAssembly.RuntimeError);
  assert.equal(e.index.value,0x100403000n);
  assert.equal(e.count.value,0x100000001n);
  assert.deepEqual(Buffer.from(e.memory.buffer,0x2000,8),Buffer.alloc(8,0x6f));
});
