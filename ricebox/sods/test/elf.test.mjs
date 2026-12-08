import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { after, test } from "node:test";
import { open, run } from "../src/index.mjs";

const directory = mkdtempSync(join(tmpdir(), "sods-elf-"));
after(() => rmSync(directory, { recursive: true, force: true }));
const translator = readFileSync(process.env.SODS_WASM);
const translate = await open(translator);
let serial = 0;

function assemble(contents, script) {
  const file = join(directory, String(++serial));
  writeFileSync(file + ".s", contents);
  execFileSync("as", ["--64", "-o", file + ".o", file + ".s"]);
  if (script) writeFileSync(file + ".ld", script);
  execFileSync("ld", ["-m", "elf_x86_64", "--build-id=none",
    ...(script ? ["-T", file + ".ld"] : []), "-o", file, file + ".o"]);
  return { file, elf: readFileSync(file) };
}
function guest(body, data = "") {
  return ".global _start\n.text\n_start:\n" + body + "\n ud2\n" + data + "\n";
}
const halt = "mov $60,%eax\n syscall";
const principal = assemble(readFileSync(fileURLToPath(new URL("guest.s", import.meta.url)), "utf8"));

async function compare(fixture) {
  const native = spawnSync(fixture.file, [], { timeout: 5000 });
  assert.ifError(native.error);
  assert.equal(native.signal, null);
  const binary = translate(fixture.elf);
  const output = [[], []];
  const status = await run(binary.bytes, (fd, bytes) => {
    output[fd - 1].push(Buffer.from(bytes));
    return bytes.length;
  });
  assert.equal(status, native.status);
  assert.deepEqual(Buffer.concat(output[0]), native.stdout);
  assert.deepEqual(Buffer.concat(output[1]), native.stderr);
  return { ...binary, status, output };
}

test("real process: backward edge, arithmetic, stdout and exit 37", async () => {
  const result = await compare(principal);
  assert.equal(result.status, 37);
  assert.equal(Buffer.concat(result.output[0]).toString(), "sods: native ELF\n");
  assert.ok(result.decoded < 50); // 1,000 iterations do not require new decoding.
});

test("only byte transport is imported; repeated translations are byte-identical", () => {
  const a = translate(principal.elf), b = translate(principal.elf);
  assert.equal(WebAssembly.Module.imports(new WebAssembly.Module(translator)).length, 0);
  assert.deepEqual(WebAssembly.Module.imports(new WebAssembly.Module(a.bytes)),
    [{ module: "io", name: "write", kind: "function" }]);
  assert.deepEqual(a.bytes, b.bytes);
  assert.equal(a.decoded, b.decoded);
});

test("empty output, direct jump and exit status truncation", async () => {
  const r = await compare(assemble(guest("mov $293,%edi\n jmp 1f\n ud2\n1: " + halt)));
  assert.equal(r.status, 37);
});

test("stderr and BSS zero-fill", async () => {
  const r = await compare(assemble(guest(
    "lea space(%rip),%rsi\n mov $8,%edx\n mov $2,%edi\n mov $1,%eax\n syscall\n mov %eax,%edi\n" + halt,
    ".bss\nspace: .skip 8")));
  assert.equal(r.status, 8);
  assert.deepEqual(Buffer.concat(r.output[1]), Buffer.alloc(8));
});

test("high 32 bits cleared, REX extensions, arithmetic and restored RFLAGS", async () => {
  const r = await compare(assemble(guest(
    "movabs $0xffffffffff010203,%r9\n mov $0xffffffff,%r9d\n add $1,%r9d\n" +
    "mov $37,%edi\n jz 1f\n mov $98,%edi\n1: " + halt)));
  assert.equal(r.status, 37);
});

test("two distinct x86 instruction starts may overlap", async () => {
  const r = await compare(assemble(guest(
    "xor %eax,%eax\n jz second\n .byte 0xb8\nsecond: .byte 0xb8,37,0,0,0\n mov %eax,%edi\n" + halt)));
  assert.equal(r.status, 37);
  assert.equal(r.emitted, r.decoded);
});

test("a loop's guest work grows without growing or repeating translation", async () => {
  // Both large literals have the same signed LEB width; MOV ECX,ECX strips
  // the high bits before the guest loop. A different LEB width is not work.
  const template = (n) => guest(`movabs $${0x10000000000+n},%rcx\n mov %ecx,%ecx\n1: dec %ecx\n jnz 1b\n mov $37,%edi\n` + halt);
  const short = await compare(assemble(template(1000)));
  const long = await compare(assemble(template(1000000)));
  for (const r of [short, long]) {
    assert.equal(r.status, 37);
    assert.equal(r.emitted, r.decoded);
  }
  assert.deepEqual([short.decoded,short.blocks,short.bytes.length],
    [long.decoded,long.blocks,long.bytes.length]);
});

test("arithmetic flags visible through the native SYSCALL clobber of R11", async () => {
  // EBADF makes the observation syscall perform no output. MOV preserves flags.
  const observe = "mov $1,%eax\n mov $-1,%edi\n mov $0,%edx\n syscall\n mov %r11d,%edi\n" + halt;
  for (const arithmetic of [
    "mov $0xffffffff,%eax\n add $1,%eax",
    "mov $0x80000000,%eax\n sub $1,%eax",
    "movabs $0xffffffffffffffff,%r9\n add $1,%r9\n inc %r9",
    "mov $0,%r10d\n cmp $1,%r10d\n dec %r10d",
  ]) await compare(assemble(guest(arithmetic + "\n" + observe)));
});

test("short writes are returned to the guest, not converted to full success", async () => {
  const simple = assemble(guest("mov $1,%eax\n mov $1,%edi\n lea msg(%rip),%rsi\n mov $3,%edx\n syscall\n mov %eax,%edi\n" + halt, ".section .rodata\nmsg: .ascii \"abc\""));
  const p = translate(simple.elf);
  assert.equal(await run(p.bytes, (fd,bytes) => {
    assert.equal(fd,1);
    assert.equal(Buffer.from(bytes).toString(),"abc");
    return 1;
  }),1);
});

test("declared file ranges, mapping alignment and executable permissions are enforced", () => {
  const original = principal.elf;
  const ph = Number(original.readBigUInt64LE(32));
  const count = original.readUInt16LE(56);
  let code;
  for(let i=0;i<count;i++) {
    const at=ph+i*56;
    if (original.readUInt32LE(at)===1 && (original.readUInt32LE(at+4)&1)) code=at;
  }
  assert.notEqual(code,undefined);
  for(const mutate of [
    e=>e.writeBigUInt64LE(0xffffffffffffffffn,code+8),
    e=>e.writeBigUInt64LE(0n,code+40),
    e=>e.writeBigUInt64LE(7n,code+48),
    e=>e.writeUInt32LE(7,code+4),
    e=>e.writeUInt32LE(4,code+4),
  ]) {
    const e=Buffer.from(original);mutate(e);
    assert.throws(()=>translate(e),RangeError);
  }
});

test("a write to an unreadable address cannot reach transport", async () => {
  const r = await compare(assemble(guest(
    "mov $1,%eax\n mov $1,%edi\n mov $1,%edx\n xor %esi,%esi\n syscall\n mov %eax,%edi\n" + halt)));
  assert.equal(r.status, 242); // -EFAULT modulo 256
});

test("wrong class, partial header, table outside file, non-executable entry rejected", () => {
  const change = (offset, value) => { const e = Buffer.from(principal.elf); e[offset] = value; return e; };
  for (const bytes of [principal.elf.subarray(0, 63), change(4,1), change(39,255), change(31,255)])
    assert.throws(() => translate(bytes), RangeError);
});

test("unsupported CPU instruction and out-of-profile syscall trap, not exit 0", async () => {
  for (const body of ["ud2", "mov $99999,%eax\n syscall"]) {
    const p = translate(assemble(guest(body)).elf);
    await assert.rejects(run(p.bytes, () => { throw new Error("unexpected output"); }),
      WebAssembly.RuntimeError);
  }
});

for (const [name, nr, fd] of [
  ["syscall number", "0x100000001", "1"],
  ["file descriptor", "1", "0x100000001"],
]) test("Linux write consumes only the low 32 bits of its " + name, async () => {
  const r = await compare(assemble(guest(`movabs $${nr},%rax\n movabs $${fd},%rdi\n` +
    "lea value(%rip),%rsi\n mov $1,%edx\n syscall\n mov %eax,%edi\n" + halt,
    ".section .rodata\nvalue: .ascii \"Z\"")));
  assert.equal(r.status, 1);
  assert.equal(Buffer.concat(r.output[0]).toString(), "Z");
});

test("Linux exit consumes the low 32 bits of its syscall number", async () => {
  assert.equal((await compare(assemble(guest("mov $37,%edi\n movabs $0x10000003c,%rax\n syscall")))).status, 37);
});

test("write pointers and counts remain full-width", async () => {
  // For count, address zero must fail if even one byte was requested.
  for (const args of [
    "lea value(%rip),%rsi\n movabs $0x100000000,%r8\n add %r8,%rsi\n mov $1,%edx",
    "xor %esi,%esi\n movabs $0x100000000,%rdx",
  ]) {
    const r = await compare(assemble(guest(args + "\n mov $1,%edi\n mov $1,%eax\n syscall\n mov %eax,%edi\n" + halt,
      ".section .rodata\nvalue: .ascii \"Z\"")));
    assert.equal(r.status, 242); // -EFAULT
    assert.equal(r.output[0].length, 0);
  }
});

test("saved RFLAGS observes overflow above the process exit byte", async () => {
  const observe = "mov $1,%eax\n mov $-1,%edi\n mov $0,%edx\n syscall\n";
  const r = await compare(assemble(guest("xor %eax,%eax\n cmp $0,%eax\n" + observe +
    "mov %r11,%r12\n mov $0x7fffffff,%eax\n add $1,%eax\n" + observe +
    "sub %r12,%r11\n cmp $0x850,%r11\n jne 1f\n mov $37,%edi\n jmp 2f\n1: mov $99,%edi\n2: " + halt)));
  assert.equal(r.status, 37);
});

test("fallthroughs inherit their executable span, including across chunk boundaries", async () => {
  const large = assemble(guest(".rept 1024\n nop\n .endr\n mov $37,%edi\n" + halt));
  const small = assemble(guest("mov $19,%edi\n" + halt));
  // Reuse the same translator: stale candidates from a larger image or from
  // different targets at the same VA may not survive a fresh translation.
  const a = await compare(large), b = await compare(small), c = await compare(large);
  assert.equal(a.segmentSearches, 1);
  assert.equal(b.segmentSearches, 1);
  assert.equal(a.decoded, 1028);
  assert.equal(b.decoded, 4);
  assert.ok(a.chunks > 32);
  assert.equal(b.chunks, 1);
  assert.deepEqual(c.bytes, a.bytes);
  assert.deepEqual([a.status, b.status, c.status], [37, 19, 37]);
});

test("crossing a code mapping seeks exactly once; a nonconforming header order is rejected", async () => {
  const f = assemble(guest("mov $37,%edi\n jmp elsewhere",
    ".section .second,\"ax\"\n elsewhere: " + halt + "\n ud2"),
    "ENTRY(_start)\nPHDRS { a PT_LOAD FLAGS(5); b PT_LOAD FLAGS(5); }\n" +
    "SECTIONS { . = 0x401000; .text : { *(.text) } :a . = 0x805000; .second : { *(.second) } :b }");
  const r = await compare(f);
  assert.equal(r.status, 37);
  assert.equal(r.segmentSearches, 2);
  const bad = Buffer.from(f.elf), ph = Number(bad.readBigUInt64LE(32));
  const first = Buffer.from(bad.subarray(ph, ph + 56));
  bad.copy(bad, ph, ph + 56, ph + 112);
  first.copy(bad, ph + 56);
  assert.throws(() => translate(bad), RangeError);
});

test("an unmapped or non-executable successor faults only on a taken edge", async () => {
  for (const target of ["0x700000", "noexec"]) {
    const source = (n) => assemble(guest("xor %eax,%eax\n cmp $" + n +
      ",%eax\n jne " + target + "\n mov $37,%edi\n" + halt, ".section .rodata\nnoexec: .byte 0"));
    assert.equal((await compare(source(0))).status, 37);
    const program = translate(source(1).elf);
    await assert.rejects(run(program.bytes, () => { throw new Error("unexpected output"); }),
      WebAssembly.RuntimeError);
  }
});

test("the exact start index stores sparse pages inline and promotes only on demand", () => {
  const shape = (asm) => {
    const r = translate(assemble(guest(asm)).elf);
    return [r.decoded, r.indexPages, r.pageTables, r.chunks, r.indexScratch];
  };
  assert.deepEqual(shape("ud2"), [1, 1, 0, 0, 0]);
  assert.deepEqual(shape("jmp 1f\n .balign 4096\n1: ud2"), [2, 2, 0, 0, 0]);
  assert.deepEqual(shape("jmp 1f\n .balign 32\n1: ud2"), [2, 1, 1, 0, 512]);
  assert.deepEqual(shape("nop\n ud2"), [2, 1, 1, 1, 576]);
  // Previous directories and arena slots are not zeroed on a new input.
  assert.deepEqual(shape("ud2"), [1, 1, 0, 0, 0]);
});

test("growing index scratch preserves the source and reuses the high water mark", async () => {
  // Only two instructions per page; no guest loop and no search benchmark.
  const independent = translate(assemble(guest("mov $37,%edi\n" + halt)).elf);
  const f = assemble(guest(".rept 130\n nop\n jmp 1f\n .balign 4096\n1:\n .endr\n mov $37,%edi\n" + halt));
  const a = await compare(f);
  assert.equal(a.status, 37);
  assert.equal(a.indexPages, 131);
  assert.equal(a.indexScratch, 131 * (512 + 64));
  assert.equal(a.indexReserved, 2 * 65536);
  const tiny = translate(assemble(guest("ud2")).elf);
  assert.equal(tiny.indexScratch, 0);
  assert.equal(tiny.indexReserved, a.indexReserved);
  const replay = translate(f.elf);
  assert.equal(replay.indexReserved, a.indexReserved);
  assert.deepEqual(replay.bytes, a.bytes);
  // Published code is owned by its caller, not a view of a Wasm buffer that
  // may be detached on a later resize.
  assert.equal(await run(independent.bytes, () => { throw new Error("unexpected output"); }), 37);
});
