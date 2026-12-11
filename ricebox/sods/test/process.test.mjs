import assert from "node:assert/strict";
import { test } from "node:test";
import { run } from "../src/index.mjs";
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { startWitness, assemble, compare, guest, halt, principal, translate } from "./native-oracle.mjs";

test("a pure BSS PT_LOAD owns memory but no bytes at its nominal file offset", async () => {
  for (const address of ["0x400000", "0x100400000"]) {
    const script = `ENTRY(_start)
      PHDRS { text PT_LOAD FILEHDR PHDRS FLAGS(5); state PT_LOAD FLAGS(6); }
      SECTIONS { . = ${address} + SIZEOF_HEADERS; .text : { *(.text) } :text
        . = ALIGN(0x1000); .bss : { *(.bss) } :state
        /DISCARD/ : { *(.note*) *(.comment*) } }`;
    const f = assemble(guest("mov slot(%rip),%rdi\n cmp $0,%rdi\n jne fail\n" +
      "mov $37,%eax\n mov %rax,slot(%rip)\n mov slot(%rip),%rdi\n" + halt +
      "\nfail: mov $99,%edi\n" + halt, ".bss\nslot: .skip 8"), script);
    const ph = Number(f.elf.readBigUInt64LE(32)) + 56;
    assert.equal(f.elf.readUInt32LE(ph), 1);
    assert.equal(f.elf.readBigUInt64LE(ph + 32), 0n);
    assert.equal(f.elf.readBigUInt64LE(ph + 40), 8n);
    // GNU ld may place a no-file-bytes segment inside or past EOF. Give both
    // engines the same legal, deliberately beyond-EOF offset on every binutils.
    const length = BigInt(f.elf.length), align = f.elf.readBigUInt64LE(ph + 48);
    assert.ok(align > 1n && (align & (align - 1n)) === 0n);
    const page = (length / align + 1n) * align;
    f.elf.writeBigUInt64LE(page + f.elf.readBigUInt64LE(ph + 16) % align, ph + 8);
    writeFileSync(f.file, f.elf);
    assert.ok(f.elf.readBigUInt64LE(ph + 8) > length);
    assert.equal((await compare(f)).status, 37);
    // With even one file-backed byte that beyond-EOF offset really is bad.
    const broken = Buffer.from(f.elf);
    broken.writeBigUInt64LE(1n, ph + 32);
    assert.throws(() => translate(broken), /unsupported ELF/);
    // The empty range does not waive p_offset / p_vaddr alignment.
    broken.writeBigUInt64LE(0n, ph + 32);
    broken.writeBigUInt64LE(broken.readBigUInt64LE(ph + 8) + 1n, ph + 8);
    assert.throws(() => translate(broken), /unsupported ELF/);
  }
});

test("actual AMD64 process entry: aligned stack, argv, envp, auxv, red zone and separate streams", async () => {
  const f = assemble(readFileSync(new URL("process-entry.s", import.meta.url), "utf8"));
  const a = await compare(f, { argv: ["./guest", "A☕B", ""], env: ["E=local"] });
  const b = await compare(f, { argv: ["other-name", "again", ""], env: ["X=again"] });
  assert.equal(a.status, 37);
  assert.equal(b.status, 37);
  assert.deepEqual(a.bytes, b.bytes);
  assert.equal(Buffer.concat(a.output[0]).toString(), "A☕B");
  assert.equal(Buffer.concat(a.output[1]).toString(), "E=local");
  assert.equal(Buffer.concat(b.output[0]).toString(), "again");
  assert.equal(Buffer.concat(b.output[1]).toString(), "X=again");
  const compiled = await WebAssembly.compile(a.bytes);
  const seen = [];
  const capture = (fd, data) => { seen.push([fd, Buffer.from(data)]); return data.length; };
  const raw = Uint8Array.of(0xff, 0xfe, 0x80, 0x41, 0x42);
  // Node's native spawn API accepts text, not arbitrary argv bytes. A tiny
  // independent native execve caller supplies exactly the same byte vector.
  const driver = assemble(guest("mov 16(%rsp),%rdi\n lea av(%rip),%rsi\n lea ev(%rip),%rdx\n" +
    "mov $59,%eax\n syscall\n mov $111,%edi\n" + halt,
    ".section .rodata\ntitle: .asciz \"reuse\"\nraw: .byte 255,254,128,65,66,0\nempty: .byte 0\n"+
    "environment: .asciz \"Y=bytes\"\n.balign 8\nav: .quad title,raw,empty,0\nev: .quad environment,0"));
  const nativeRaw = spawnSync(driver.file, [f.file], {timeout: 5000});
  assert.ifError(nativeRaw.error);
  assert.equal(nativeRaw.status, 37);
  assert.equal(await run(compiled, capture, {argv: ["reuse", raw, ""], env: ["Y=bytes"]}), 37);
  assert.deepEqual(seen, [[1, nativeRaw.stdout], [2, nativeRaw.stderr]]);
  assert.deepEqual(nativeRaw.stdout, Buffer.from(raw));
  seen.length = 0;
  assert.equal(await run(compiled, capture, {argv: ["reuse", "again", ""], env: ["X=again"]}), 37);
  assert.deepEqual(seen, [[1, Buffer.from("again")], [2, Buffer.from("X=again")]]);
});

test("static and register-indexed data operands, negative displacement and zero extension", async () => {
  const f = assemble(guest("lea words(%rip),%r13\n mov $2,%r12d\n movabs $0xfffffffe12345678,%rsi\n" +
    "mov %rsi,-8(%r13,%r12,8)\n mov words+8(%rip),%r14\n cmp %rsi,%r14\n jne 1f\n" +
    "mov $0x80000025,%eax\n mov %eax,-8(%r13,%r12,8)\n mov -8(%r13,%r12,8),%eax\n" +
    "movabs $0x80000025,%rsi\n cmp %rsi,%rax\n jne 1f\n mov $37,%edi\n jmp 2f\n1: mov $99,%edi\n2: " + halt,
    ".bss\n.balign 8\nwords: .skip 32"));
  assert.equal((await compare(f)).status,37);
});

test("read-only, unmapped and cross-boundary accesses cannot write or report success", async () => {
  for (const body of ["mov %rax,constant(%rip)", "lea constant(%rip),%r8\n mov %rax,(%r8)",
    "xor %r8d,%r8d\n mov (%r8),%rax", "lea constant+6(%rip),%r8\n mov (%r8),%rax"]) {
    // Put the final byte at an actual page end. The system linker may put a
    // GNU property note after ordinary .rodata; that is valid mapped memory.
    const f = assemble(guest(body + "\n mov $0,%edi\n" + halt,
      ".section .rodata\nconstant: .quad 1"),
      "ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); r PT_LOAD FLAGS(4); }\n" +
      "SECTIONS { . = 0x401000; .text : { *(.text) } :x . = 0x403ff8; " +
      ".rodata : { *(.rodata) } :r /DISCARD/ : { *(.note*) } }");
    await assert.rejects(run(translate(f.elf).bytes, () => { throw new Error("unexpected I/O"); }),
      WebAssembly.RuntimeError, body);
  }
});

test("invalid process input fails before guest output", async () => {
  const bytes = translate(principal.elf).bytes;
  for (const argv of [[], ["bad\0data"], Array(257).fill(""), ["☕".repeat(22000)]])
    await assert.rejects(run(bytes, () => { throw new Error("unexpected I/O"); }, { argv, env: [] }),
      e => e instanceof RangeError || e instanceof TypeError);
  const {instance} = await WebAssembly.instantiate(bytes, { io: { write() { throw new Error("unexpected I/O"); } } });
  const e = instance.exports;
  new DataView(e.memory.buffer).setUint32(e.lengths.value, 0xffffffff, true);
  assert.throws(() => startWitness(e, 1,0,1), WebAssembly.RuntimeError);
  // Even a failed raw startup consumes the instance, not a later process.
  new DataView(e.memory.buffer).setUint32(e.lengths.value, 0, true);
  assert.throws(() => startWitness(e, 1,0,1), WebAssembly.RuntimeError);
});
