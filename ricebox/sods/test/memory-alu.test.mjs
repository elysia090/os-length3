import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { observeGlobals } from "./observe-globals.mjs";
import { run } from "../src/index.mjs";
import { startWitness, assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

const leftGuard = 0x0102030405060708n, rightGuard = 0xa1a2a3a4a5a6a7a8n;
const region = 0x1122334480000001n, register = 0xdeadbeef7fffffffn;
for (const width of [32,64]) {
  test(`memory ALU (${width} bit): operand order, widths, unchanged bytes and defined flags`, async () => {
    const suffix = width === 32 ? "l" : "q", reg = width === 32 ? "%r8d" : "%r8";
    const addr = "-5(%r13,%r12,8)", body = [], samples = [];
    function add(op, args, writeDest, rhs, where, lhs, carryIn = 1) {
      samples.push({op, args, writeDest, rhs, where, lhs, carryIn});
    }
    for (const op of ["add","or","and","sub","xor","cmp","test"]) {
      // TEST is commutative but x86 defines only register -> r/m, not its reverse.
      add(op, `${reg},${addr}`, !["cmp","test"].includes(op), register, "mem", region);
      if (op !== "test")
        add(op, `${addr},${reg}`, op !== "cmp", region, "reg", register);
      for (const imm of [-1n, 0x12345678n])
        add(op, `$${imm},word(%rip)`, !["cmp","test"].includes(op), imm, "mem", region);
    }
    for (const op of ["inc","dec"])
      for (const carryIn of [0, 1]) add(op, addr, true, 1n, "mem", region, carryIn);
    // Five words: destination register, memory, defined flags, adjacent guards.
    const stride = 40, count = samples.length;
    body.push("lea word-3(%rip),%r13\n mov $1,%r12d\n mov $1,%edi\n xor %esi,%esi\n xor %edx,%edx");
    samples.forEach(({op,args,carryIn},i) => {
      body.push(`movabs $0x${region.toString(16)},%r15\n mov %r15,word(%rip)
        movabs $0x${register.toString(16)},%r8\n mov $0,%eax\n cmp $${carryIn},%eax
        ${op}${suffix} ${args}
        mov $1,%eax\n syscall\n mov %r11,%r9
        and $${["or","and","xor","test"].includes(op) ? 0x8c5 : 0x8d5},%r9d
        mov %r8,result+${i*stride}(%rip)\n mov word(%rip),%r10
        mov %r10,result+${i*stride+8}(%rip)\n mov %r9,result+${i*stride+16}(%rip)
        mov left_guard(%rip),%r10\n mov %r10,result+${i*stride+24}(%rip)
        mov right_guard(%rip),%r10\n mov %r10,result+${i*stride+32}(%rip)`);
    });
    body.push(`mov $1,%eax\n lea result(%rip),%rsi\n mov $${count*stride},%edx\n syscall
      mov $37,%edi\n ${halt}`);
    const f = assemble(guest(body.join("\n"),
      `.data\n.byte 0x55\nleft_guard: .quad ${leftGuard}\nword: .quad 0\nright_guard: .quad ${rightGuard}\n.bss\nresult: .skip ${count*stride}`));
    const result = await compare(f);
    assert.equal(result.status, 37);
    const bytes = Buffer.concat(result.output[0]);
    assert.equal(bytes.length, count * stride);
    const trunc = x => BigInt.asUintN(width, x), sign = 1n << BigInt(width - 1);
    samples.forEach(({op,writeDest,lhs,rhs,where,carryIn},i) => {
      const a = trunc(lhs), b = trunc(rhs);
      let val, cf = false, af = false, of = false;
      if (op === "or") val = a | b;
      else if (op === "and" || op === "test") val = a & b;
      else if (op === "xor") val = a ^ b;
      else {
        const plus = op === "add" || op === "inc";
        val = trunc(plus ? a+b : a-b);
        cf = op === "inc" || op === "dec" ? Boolean(carryIn) : (plus ? val < a : a < b);
        of = Boolean((plus ? ~(a^b) : a^b) & (a^val) & sign);
        af = Boolean((a ^ b ^ val) & 16n);
      }
      const pf = Number(val & 255n).toString(2).replaceAll("0","").length % 2 === 0;
      const flags = Number(cf) | Number(pf)<<2 | Number(af)<<4 | Number(!val)<<6 |
        Number(Boolean(val & sign))<<7 | Number(of)<<11;
      let mem = region, r = register;
      if (writeDest && where === "reg") r = val; // 32-bit register results clear their upper half.
      if (writeDest && where === "mem") mem = width === 32 ? (region & ~0xffffffffn) | val : val;
      assert.deepEqual([0,8,16,24,32].map(k => bytes.readBigUInt64LE(i*stride+k)),
        [r, mem, BigInt(flags), leftGuard, rightGuard], `${op}${suffix} ${samples[i].args}, CF in=${carryIn}`);
    });
  });
}

test("CMP/TEST can read a read-only word; even an unchanged RMW requires write permission", async () => {
  const data = ".section .rodata\nword: .quad 3", end = "mov $37,%edi\n" + halt;
  assert.equal((await compare(assemble(guest("cmpl $3,word(%rip)\n jne bad\n" +
    "testq $1,word(%rip)\n jz bad\n" + end + "\nbad: mov $99,%edi\n" + halt, data)))).status,37);
  for (const op of ["addq $0,word(%rip)", "lea word(%rip),%r8\n orl $0,(%r8)",
    "xor %r8d,%r8d\n sub (%r8),%eax"]) {
    const f = assemble(guest(op + "\n" + end,data));
    assert.equal(spawnSync(f.file,[],{timeout:1000}).signal,"SIGSEGV");
    await assert.rejects(run(translate(f.elf).bytes, () => assert.fail("unexpected I/O")),
      WebAssembly.RuntimeError);
  }
});

test("an untaken modifying edge neither faults nor touches its operand", async () => {
  const f = assemble(guest("mov $2,%eax\n cmp $1,%eax\n ja done\n" +
    "xor %r12d,%r12d\n andq $0,(%r12)\ndone: mov $37,%edi\n" + halt));
  assert.equal((await compare(f)).status, 37);
});

// The instruction is identical in all three ELFs. A write of the initial bytes
// marks the last observable point before the ADD. MOV does not change flags.
test("RMW commits its whole word and flags together, or changes neither", async () => {
  const cases = [
    { name: "complete RW word", flags: 6, wordBytes: 8, commits: true },
    { name: "read-only word", flags: 4, wordBytes: 8, commits: false },
    { name: "half a word at the end of RW", flags: 6, wordBytes: 4, commits: false },
  ];
  for (const {name, flags, wordBytes, commits} of cases) {
    const marker = Buffer.from([0x61,0xff,0x62,0,0x63,0,0x64,0, 1,0,0,0,0,0,0,0]).subarray(0, 8 + wordBytes);
    const layout = `ENTRY(_start)
      PHDRS { code PT_LOAD FLAGS(5); operand PT_LOAD FLAGS(${flags}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :code
                 . = 0x405000; .operand : { *(.operand) } :operand }`;
    const f = assemble(guest(`lea operand+8(%rip),%r13
      mov $0x80000000,%ebx; add %ebx,%ebx
      lea operand(%rip),%rsi; mov $${marker.length},%edx; mov $2,%edi; mov $1,%eax; syscall
      mov $0x155,%r11
      addq $1,(%r13)
      mov $71,%edi; ${halt}`,
      `.section .operand,"${flags === 6 ? "aw" : "a"}",@progbits\noperand: .byte ${[...marker].join(",")}`), layout);

    // Linux enforces the RO permission but maps the partial RW segment by page.
    const native = spawnSync(f.file, [], { timeout: 1000 });
    assert.ifError(native.error);
    assert.equal(native.signal, flags === 4 ? "SIGSEGV" : null, name);
    assert.equal(native.status, flags === 4 ? null : 71, name);
    assert.deepEqual(native.stdout, Buffer.alloc(0), name);
    assert.deepEqual(native.stderr, marker, name);

    const {bytes} = translate(f.elf), outputs = [];
    const original = run(bytes, (fd, b) => { outputs.push([fd, Buffer.from(b)]); return b.length; });
    if (commits) assert.equal(await original, 71, name);
    else await assert.rejects(original, WebAssembly.RuntimeError);
    assert.deepEqual(outputs, [[2, marker]], name);

    let api, before, beforeFlags, offset;
    function write(fd, address, count) {
      assert.equal(before, undefined);
      assert.equal(fd, 2);
      assert.equal(count, marker.length);
      offset = address;
      before = Buffer.from(new Uint8Array(api.memory.buffer, offset, 24));
      assert.deepEqual(before.subarray(0, count), marker, name);
      beforeFlags = api.rmwFlags.value;
      return count;
    }
    // R11 receives the old flags on SYSCALL, but the guest overwrote R11.
    // This is the original RFLAGS global, not a syscall copy or tracing instruction.
    const {instance} = await WebAssembly.instantiate(observeGlobals(bytes, [["rmwFlags", 16]]), {io: {write}});
    api = instance.exports;
    new DataView(api.memory.buffer).setUint32(api.lengths.value, 0, true);
    new Uint8Array(api.memory.buffer)[api.strings(1)] = 0;
    if (commits) assert.equal(startWitness(api, 1, 0, 1), 71, name);
    else assert.throws(() => startWitness(api, 1, 0, 1), WebAssembly.RuntimeError);
    // The first 8 bytes guard the word at +8; the last 8 guard its far side.
    assert.equal(beforeFlags & 0x8d5n, 0x845n, name);
    const expected = Buffer.from(before);
    if (commits) expected.writeBigUInt64LE(2n, 8);
    assert.deepEqual(Buffer.from(new Uint8Array(api.memory.buffer, offset, 24)), expected, name + ": bytes");
    assert.equal(api.rmwFlags.value, commits ? beforeFlags & ~0x8d5n : beforeFlags, name + ": RFLAGS");
  }
});
