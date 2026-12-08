import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import { assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

test("direct calls expose a real return PC on the guest stack and nested returns restore RSP", async () => {
  const program = assemble(guest(`
    mov %rsp, %r13
    mov $3, %ecx
    mov $1, %edi
    call recurse
    after_outer: cmp %rsp,%r13
    jne bad
    add $33,%edi
    ${halt}
  recurse:
    inc %edi
    cmp $0,%ecx
    je leaf
    dec %ecx
    call recurse
    after_inner: ret
  leaf:
    leaq after_inner(%rip),%r9
    mov (%rsp),%r8
    cmp %r8,%r9
    jne bad
    dec %edi
    ret
  bad: mov $99,%edi
    ${halt}`));
  const result = await compare(program);
  assert.equal(result.status, 37);
  assert.equal(result.decoded, result.emitted);
});

test("PUSH RSP, POP RSP, extended registers, signed immediates and RET imm16", async () => {
  const f = assemble(guest(`
    mov %rsp,%r10
    push %rsp
    mov (%rsp),%r11
    cmp %r10,%r11
    jne fail
    pop %rsp
    cmp %r10,%rsp
    jne fail
    push $-128
    pop %r12
    cmp $-128,%r12
    jne fail
    push $-129
    push %r12
    mov $0,%r12d
    pop %r12
    cmp $-128,%r12
    jne fail
    call callee
    cmp %r10,%rsp
    jne fail
    mov $37,%edi
    ${halt}
  callee: mov 8(%rsp),%r11
    cmp $-129,%r11
    jne fail
    ret $8
  fail: mov $99,%edi
    ${halt}`));
  assert.equal((await compare(f)).status, 37);
});

test("RET follows a changed guest word to another known continuation, never a shadow stack", async () => {
  // Make both CALL sites reachable to the translator, but only the first
  // dynamically true. The guest rewrites that call's return to the second.
  const f = assemble(guest(`
    mov $2,%edi
    cmp $2,%edi
    jne alternate
    call select
  wrong: mov $99,%edi
    ${halt}
  alternate: call select
  second: mov $37,%edi
    ${halt}
  select: lea second(%rip),%r10
    mov %r10,(%rsp)
    ret`));
  assert.equal((await compare(f)).status, 37);
});

// Observe the original register values at a trap without changing any
// instruction, initializing extra globals, or extending the product API.
// Only the export section of this already emitted module is rewritten.
function registersAtTrap(bytes) {
  const read = (r) => {
    let value = 0, shift = 0, b;
    do { b = bytes[r.at++]; value |= (b & 127) << shift; shift += 7; } while (b & 128);
    return value;
  };
  const encode = (x) => {
    const b = [];
    do { const n = x & 127; x >>>= 7; b.push(n | (x ? 128 : 0)); } while (x);
    return b;
  };
  const r = { at: 8 };
  while (r.at < bytes.length) {
    const start = r.at, kind = bytes[r.at++], length = read(r), end = r.at + length;
    if (kind !== 7) { r.at = end; continue; }
    const count = read(r);
    const exports = [...encode(count + 2), ...bytes.subarray(r.at, end)];
    for (const [name, index] of [["rsp", 4], ["before", 12]]) {
      exports.push(name.length, ...Buffer.from(name), 3, index);
    }
    return Buffer.concat([bytes.subarray(0, start), Uint8Array.of(7, ...encode(exports.length)),
      Uint8Array.from(exports), bytes.subarray(end)]);
  }
  throw new Error("missing guest export section");
}

test("faulting stack operations do not consume RSP or call an output transport", async () => {
  for (const body of [
    "mov $1,%esp; mov %rsp,%r12; ret",
    "mov $1,%esp; mov %rsp,%r12; pop %r11",
    "movabs $0x1000000000001234,%r11; push %r11; mov %rsp,%r12; ret",
    "lea ro+8(%rip),%rsp; mov %rsp,%r12; push $37",
  ]) {
    const f = assemble(guest(body, '.section .rodata\nro: .quad 0'));
    const native = spawnSync(f.file, [], { timeout: 1000 });
    assert.equal(native.signal, "SIGSEGV");
    const { bytes } = translate(f.elf);
    let calls = 0;
    const write = () => { ++calls; return 0; };
    await assert.rejects(run(bytes, write), WebAssembly.RuntimeError);
    const { instance: { exports: api } } = await WebAssembly.instantiate(registersAtTrap(bytes), { io: { write } });
    new DataView(api.memory.buffer).setUint32(api.lengths.value, 0, true);
    new Uint8Array(api.memory.buffer)[api.strings(1)] = 0;
    assert.throws(() => api.run(1, 0, 1), WebAssembly.RuntimeError);
    assert.notEqual(api.before.value, 0n);
    assert.equal(api.rsp.value, api.before.value);
    assert.equal(calls, 0);
  }
});

test("many direct sites share one exact return dispatcher across nonmonotone discovery order", async () => {
  const body = ["xor %edi,%edi", "jmp a0", "callee: inc %edi; ret"];
  // Discovery follows the permutation, while addresses are deliberately in
  // a different order. Each return takes a distinct path through the index.
  const tickets = Array.from({ length: 97 }, (_, i) => (i * 31) % 97);
  const next = new Map(tickets.map((item, i) => [item, i+1 < tickets.length ? "a"+tickets[i+1] : "done"]));
  for (let j=0; j<tickets.length; ++j)
    body.push(`a${j}: call callee; jmp ${next.get(j)}`);
  body.push(`done: ${halt}`);
  const result = await compare(assemble(guest(body.join("\n"))));
  assert.equal(result.status, 97);
  assert.equal(result.decoded, result.emitted);
});
