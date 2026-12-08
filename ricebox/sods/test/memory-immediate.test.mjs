import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

const hello = `mov $1,%eax
  mov $1,%edi
  lea data(%rip),%rsi
  mov $32,%edx
  syscall
  mov $37,%edi
  ${halt}`;
const region = ".data\ndata: .fill 32,1,0xaa";

test("C7 RIP displacement includes its immediate; sign, width, flags and neighbors match Linux", async () => {
  const f = assemble(guest(`xor %esi,%esi
    xor %edx,%edx
    mov $1,%edi
    mov $0x80000000,%eax
    add $0x80000000,%eax
    mov $1,%eax
    syscall
    mov %r11,%r14
    movq $-2147483648,data+3(%rip)
    movl $0x87654321,data+13(%rip)
    mov $1,%eax
    syscall
    cmp %r11,%r14
    jne bad
    ${hello}
  bad: mov $99,%edi
    ${halt}`, region));
  const result = await compare(f);
  assert.equal(result.status, 37);
  const expected = Buffer.alloc(32, 0xaa);
  expected.writeBigInt64LE(-2147483648n, 3);
  expected.writeUInt32LE(0x87654321, 13);
  assert.deepEqual(Buffer.concat(result.output[0]), expected);
});

test("C7 SIB addresses a full-width base and index with signed displacement", async () => {
  const f = assemble(guest(`lea data+5(%rip),%r13
    mov $1,%r12d
    movq $-7,-8(%r13,%r12,4)
    movl $0x76543210,12(%r13)
    ${hello}`, region));
  const result = await compare(f);
  assert.equal(result.status, 37);
  const expected = Buffer.alloc(32, 0xaa);
  expected.writeBigInt64LE(-7n, 1);
  expected.writeUInt32LE(0x76543210, 17);
  assert.deepEqual(Buffer.concat(result.output[0]), expected);
});

// The writable sentinel occupies the last 4 bytes of a real mapped page.
// Both a fixed and a dynamic crossing must trap without changing those bytes.
const layout = `ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); rw PT_LOAD FLAGS(6); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :x . = 0x403ffc;
    .data : { *(.data) } :rw /DISCARD/ : { *(.note*) } }`;
test("C7 enforces whole-span write permission; reserved extensions never act as stores", async () => {
  for (const [body, signal] of [
    ["movq $-1,data(%rip)", "SIGSEGV"],
    ["lea data(%rip),%r12\n movq $-1,(%r12)", "SIGSEGV"],
    ["movl $-1,_start(%rip)", "SIGSEGV"],
    ["lea data(%rip),%rax\n .byte 0xc7,0x08,0xff,0xff,0xff,0xff", "SIGILL"],
  ]) {
    const f = assemble(guest(body + "\n mov $99,%edi\n" + halt,
      ".data\ndata: .long 0x375a3cb1"), layout);
    const native = spawnSync(f.file, [], { timeout: 1000 });
    assert.equal(native.signal, signal, body);
    const { bytes } = translate(f.elf);
    const { instance } = await WebAssembly.instantiate(bytes, { io: {
      write() { assert.fail("output after fault"); },
    } });
    const e = instance.exports;
    const mem = new DataView(e.memory.buffer), sentinel = 0x403ffc - 0x401000;
    assert.equal(mem.getUint32(sentinel, true), 0x375a3cb1);
    mem.setUint32(e.lengths.value, 0, true);
    assert.throws(() => startWitness(e, 1, 0, 1), WebAssembly.RuntimeError);
    assert.equal(mem.getUint32(sentinel, true), 0x375a3cb1);
  }
  // No bytes are borrowed from file padding or a following segment.
  const short = assemble(".global _start\n.text\n_start: .byte 0x48,0xc7,0x02,0x7f\n");
  await assert.rejects(run(translate(short.elf).bytes, () => assert.fail("invalid I/O")),
    WebAssembly.RuntimeError);
});
