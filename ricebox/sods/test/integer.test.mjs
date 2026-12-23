import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import { assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

const end = "mov $37,%edi\n" + halt + "\nwrong: mov $99,%edi\n" + halt;
// Linux SYSCALL copies the original RFLAGS into R11. An empty write lets
// the guest examine them without a test-only CPU instruction.
const writeZero = "mov $1,%eax\n syscall";
const knownFlags = "mov $0x80000000,%eax\n add $0x80000000,%eax";
const init = "mov $1,%edi\n xor %esi,%esi\n xor %edx,%edx";

test("CDQE/CWDE sign-extend only the source subregister and preserve flags", async () => {
  for (const [operation, source, expected] of [
    ["cltq", "0x7654321080000000", "0xffffffff80000000"],
    ["cltq", "0xffffffff7fffffff", "0x7fffffff"],
    ["cltq", "0x40000000ffffffff", "0xffffffffffffffff"],
    ["cltq", "0xffff000000000000", "0"],
    ["cwtl", "0x76543210dead8000", "0xffff8000"],
    ["cwtl", "0x8000000080007fff", "0x7fff"],
  ]) {
    const p = assemble(guest(`${init}
      ${knownFlags}
      ${writeZero}
      mov %r11,%r13
      movabs $${source},%rax
      ${operation}
      mov %rax,%r14
      ${writeZero}
      cmp %r13,%r11
      jne wrong
      movabs $${expected},%r15
      cmp %r15,%r14
      jne wrong
      ${end}`));
    assert.equal((await compare(p)).status, 37);
  }
});

test("TEST sets all defined flags but writes neither register operand", async () => {
  for (const [op, dst, lhs, rhs, flags] of [
    ["testq %r9,%r8", "%r8", "0x8000000000000000", "-1", 0x84],
    ["testl %r9d,%r8d", "%r8", "0xffff000000000001", "2", 0x44],
    ["testq $-1,%r8", "%r8", "0x100000080", "0", 0],
    ["testl $0xff,%eax", "%rax", "0x1234000000000003", "0", 4],
  ]) {
    const p = assemble(guest(`${init}
      ${knownFlags}
      movabs $${lhs},${dst}
      movabs $${rhs},%r9
      mov ${dst},%r12
      mov %r9,%r13
      ${op}
      mov ${dst},%r14
      ${writeZero}
      and $0x8c5,%r11d
      cmp $${flags},%r11d
      jne wrong
      cmp %r14,%r12
      jne wrong
      cmp %r9,%r13
      jne wrong
      ${end}`));
    assert.equal((await compare(p)).status, 37); // AF is architecturally undefined for TEST.
  }
});

test("alignment NOPs consume one full encoding but never read the apparent operand", async () => {
  const pads = ["0f 1f 00", "0f 1f 44 88 7f", "41 0f 1f 00",
    "66 66 2e 0f 1f 84 00 00 00 00 00", "66 ".repeat(14) + "90"];
  const lines = pads.map(x => ".byte " + x.trim().split(/ +/).map(b => "0x"+b).join(",")).join("\n");
  const program = padding => assemble(guest(`movabs $0x3000000000000001,%rax
    mov %rax,%r8
    cmp %r8,%rax
    ${padding}
    jne wrong
    cmp %rax,%r8
    jne wrong
    ${end}`));
  const a = await compare(program("")), b = await compare(program(lines));
  assert.equal(b.status, 37);
  assert.equal(b.decoded - a.decoded, pads.length);
  const tooLong = program(".rept 15\n.byte 0x66\n.endr\n.byte 0x90");
  const native = spawnSync(tooLong.file, [], { timeout: 1000 });
  assert.equal(native.signal, "SIGSEGV");
  let io = 0;
  await assert.rejects(run(translate(tooLong.elf).bytes, () => { ++io; }), WebAssembly.RuntimeError);
  assert.equal(io, 0);
});

test("ENDBR64 is one four-byte no-op when CET is disabled", async () => {
  // Same PCs and instruction count. Only the original instruction in the ELF
  // data differs; the generated Wasm code section must match the plain NOP.
  const program = landing => assemble(guest(`${init}
    ${knownFlags}
    ${writeZero}
    mov %r11,%r12
    movabs $0x31415926abcdef01,%rax
    call worker
    mov %rax,%r13
    ${writeZero}
    cmp %r12,%r11
    jne wrong
    movabs $0x31415926abcdef01,%r9
    cmp %r9,%r13
    jne wrong
    ${end}
    worker: ${landing}
    ret`));
  function codeSection(bytes) {
    for (let at=8; at<bytes.length;) {
      const id=bytes[at++];
      let size=0, shift=0, byte;
      do { byte=bytes[at++]; size+=(byte&127)*2**shift; shift+=7; } while (byte&128);
      if (id===10) return bytes.subarray(at,at+size);
      at+=size;
    }
    assert.fail("missing Wasm code section");
  }
  const control=await compare(program(".byte 0x0f,0x1f,0x40,0x00"));
  const landed=await compare(program("endbr64"));
  assert.equal(landed.status,37);
  assert.equal(landed.decoded,control.decoded);
  assert.deepEqual(codeSection(landed.bytes),codeSection(control.bytes));
});

test("the 0F 1E hint space is a NOP with a complete ModRM operand", async () => {
  // ENDBR32/64 and RDSSPD/Q have no effect without CET, which is never
  // enabled. Ubuntu glibc executes RDSSPQ on its shadow-stack paths.
  for (const encoding of [
    "0xf3,0x0f,0x1e,0xfa",       // ENDBR64
    "0xf3,0x0f,0x1e,0xfb",       // ENDBR32
    "0x0f,0x1e,0xfa",           // no mandatory F3
    "0xf3,0x48,0x0f,0x1e,0xc8", // RDSSPQ %rax
    "0x0f,0x1e,0x44,0x00,0x00", // memory form, never accessed
  ]) {
    assert.equal((await compare(assemble(guest(".byte "+encoding+"\n"+end)))).status, 37);
  }
  for (const encoding of [
    "0xf0,0xf3,0x0f,0x1e,0xfa", // LOCK
    "0xf3,0x90",                // PAUSE, not REP over any NOP
  ]) {
    const image=translate(assemble(guest(".byte "+encoding+"\nmov $37,%edi\n"+halt)).elf);
    await assert.rejects(run(image.bytes,()=>assert.fail("unexpected output")),WebAssembly.RuntimeError);
  }
  // There is no ModRM byte in this last, incomplete instruction.
  const cut=assemble(".global _start\n.text\n_start: .byte 0xf3,0x0f,0x1e\n");
  await assert.rejects(run(translate(cut.elf).bytes,()=>assert.fail("unexpected output")),WebAssembly.RuntimeError);
});
