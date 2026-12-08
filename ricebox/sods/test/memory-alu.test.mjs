import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import { assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

const region = 0x1122334480000001n, register = 0xdeadbeef7fffffffn;
for (const width of [32,64]) {
  test(`memory ALU (${width} bit): operand order, widths, unchanged bytes and defined flags`, async () => {
    const suffix = width === 32 ? "l" : "q", reg = width === 32 ? "%r8d" : "%r8";
    const addr = "-5(%r13,%r12,8)", body = [], samples = [];
    function add(op, args, writeDest, rhs, where, lhs) {
      samples.push({op, args, writeDest, rhs, where, lhs});
    }
    for (const op of ["add","or","and","sub","xor","cmp","test"]) {
      // TEST is commutative but x86 defines only register -> r/m, not its reverse.
      add(op, `${reg},${addr}`, !["cmp","test"].includes(op), register, "mem", region);
      if (op !== "test")
        add(op, `${addr},${reg}`, op !== "cmp", region, "reg", register);
      for (const imm of [-1n, 0x12345678n])
        add(op, `$${imm},word(%rip)`, !["cmp","test"].includes(op), imm, "mem", region);
    }
    for (const op of ["inc","dec"]) add(op, addr, true, 1n, "mem", region);
    const count = samples.length;
    body.push("lea word-3(%rip),%r13\n mov $1,%r12d\n mov $1,%edi\n xor %esi,%esi\n xor %edx,%edx");
    samples.forEach(({op,args},i) => {
      body.push(`movabs $0x${region.toString(16)},%r15\n mov %r15,word(%rip)
        movabs $0x${register.toString(16)},%r8\n mov $0,%eax\n cmp $1,%eax
        ${op}${suffix} ${args}
        mov $1,%eax\n syscall\n mov %r11,%r9
        and $${["or","and","xor","test"].includes(op) ? 0x8c5 : 0x8d5},%r9d
        mov %r8,result+${i*24}(%rip)\n mov word(%rip),%r10
        mov %r10,result+${i*24+8}(%rip)\n mov %r9,result+${i*24+16}(%rip)`);
    });
    body.push(`mov $1,%eax\n lea result(%rip),%rsi\n mov $${count*24},%edx\n syscall
      mov $37,%edi\n ${halt}`);
    const f = assemble(guest(body.join("\n"),
      `.data\n.byte 0x55\nword: .quad 0\n.bss\nresult: .skip ${count*24}`));
    const result = await compare(f);
    assert.equal(result.status, 37);
    const bytes = Buffer.concat(result.output[0]);
    assert.equal(bytes.length, count * 24);
    const trunc = x => BigInt.asUintN(width, x), sign = 1n << BigInt(width - 1);
    samples.forEach(({op,writeDest,lhs,rhs,where},i) => {
      const a = trunc(lhs), b = trunc(rhs);
      let val, cf = false, af = false, of = false;
      if (op === "or") val = a | b;
      else if (op === "and" || op === "test") val = a & b;
      else if (op === "xor") val = a ^ b;
      else {
        const plus = op === "add" || op === "inc";
        val = trunc(plus ? a+b : a-b);
        cf = op === "inc" || op === "dec" || (plus ? val < a : a < b);
        of = Boolean((plus ? ~(a^b) : a^b) & (a^val) & sign);
        af = Boolean((a ^ b ^ val) & 16n);
      }
      const pf = Number(val & 255n).toString(2).replaceAll("0","").length % 2 === 0;
      const flags = Number(cf) | Number(pf)<<2 | Number(af)<<4 | Number(!val)<<6 |
        Number(Boolean(val & sign))<<7 | Number(of)<<11;
      let mem = region, r = register;
      if (writeDest && where === "reg") r = val; // 32-bit register results clear their upper half.
      if (writeDest && where === "mem") mem = width === 32 ? (region & ~0xffffffffn) | val : val;
      assert.deepEqual([0,8,16].map(k => bytes.readBigUInt64LE(i*24+k)), [r,mem,BigInt(flags)],
        `${op}${suffix} ${samples[i].args}`);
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
