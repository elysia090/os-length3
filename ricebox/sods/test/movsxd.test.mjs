import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import { assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

const ok = `mov $37,%edi\n ${halt}\nwrong: mov $99,%edi\n ${halt}`;
test("MOVSXD uses only the source's low 32 bits, keeps flags and honors register width", async () => {
  for (const [word,op,answer] of [
    [0x1234567880000000n,"movslq %r9d,%r12",0xffffffff80000000n],
    [0xffffffff7fffffffn,"movslq %r9d,%r12",0x7fffffffn],
    [0x00000000ffffffffn,"movslq %r9d,%r12",0xffffffffffffffffn],
    [0xffffffff00000000n,"movslq %r9d,%r12",0n],
    // REX.RB selects R12D destination and R9D source without REX.W.
    [0x1234567880000000n,".byte 0x45,0x63,0xe1",0x80000000n],
  ]) {
    const f = assemble(guest(`mov $1,%edi\n xor %esi,%esi\n xor %edx,%edx
      mov $0x80000000,%eax\n add $0x80000000,%eax
      mov $1,%eax\n syscall\n mov %r11,%r13
      movabs $0x${word.toString(16)},%r9
      mov $-1,%r12
      ${op}
      mov $1,%eax\n syscall\n cmp %r11,%r13\n jne wrong
      movabs $0x${word.toString(16)},%r10\n cmp %r10,%r9\n jne wrong
      movabs $0x${answer.toString(16)},%r10\n cmp %r10,%r12\n jne wrong
      ${ok}`));
    assert.equal((await compare(f)).status,37);
  }
});

const layout = `ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); r PT_LOAD FLAGS(4); }
  SECTIONS { . = 0x100401000; .text : { *(.text) } :x . = 0x100403ffc;
  .rodata : { *(.rodata) } :r /DISCARD/ : { *(.note*) } }`;
test("the final readable four bytes are enough; reading one byte past the page is not", async () => {
  const data = ".section .rodata\nword: .long 0x80000007";
  for (const addr of ["word(%rip)","-7(%r13,%r12,4)"]) {
    const f = assemble(guest(`lea word+3(%rip),%r13\n mov $1,%r12d
      movslq ${addr},%r10
      movabs $0xffffffff80000007,%r11\n cmp %r10,%r11\n jne wrong
      ${ok}`,data),layout);
    assert.equal((await compare(f)).status,37);
  }
  for (const addr of ["word+1(%rip)","1(%r13)"]) {
    const f = assemble(guest(`lea word(%rip),%r13\n movslq ${addr},%r10\n ${ok}`,data),layout);
    assert.equal(spawnSync(f.file,[],{timeout:1000}).signal,"SIGSEGV");
    await assert.rejects(run(translate(f.elf).bytes,() => assert.fail("unexpected I/O")),
      WebAssembly.RuntimeError);
  }
});
