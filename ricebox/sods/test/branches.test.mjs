import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { run } from "../src/index.mjs";
import { assemble, compare, guest, halt, translate } from "./native-oracle.mjs";

// The native x86 program records a bit per condition into a zeroed BSS.
// MOV and JMP between the branches leave the original CMP flags intact.
function branch(near, cc, label) {
  return near ? `.byte 15,${0x80 | cc}\n.long ${label} - . - 4`
    : `.byte ${0x70 | cc}\n.byte ${label} - . - 1`;
}
for (const width of [32, 64]) {
  const sign = 1n << BigInt(width - 1), max = 2n * sign - 1n;
  // Equal, carry without equality, overflow with either sign, even/odd parity.
  const cases = [[0n, 0n], [1n, 0n], [3n, 0n], [0n, 1n], [sign - 1n, max],
    [sign, 1n], [max, sign], [sign - 1n, sign]];
  for (const near of [false, true]) {
    test(`all 16 ${near ? "near" : "short"} conditions after a ${width}-bit comparison`, async () => {
      const body = [], expected = [];
      let seq = 0;
      for (const [a, b] of cases) {
        body.push(`movabs $${a},%r8\n movabs $${b},%r9`,
          width === 64 ? "cmp %r9,%r8" : "cmp %r9d,%r8d");
        const sa = BigInt.asIntN(width, a), sb = BigInt.asIntN(width, b);
        const signed = BigInt.asIntN(width, a - b), low = Number((a - b) & 255n);
        const p = low.toString(2).replaceAll("0", "").length % 2 === 0;
        const even = [sa - sb !== signed, a < b, a === b, a <= b,
          signed < 0n, p, sa < sb, sa <= sb];
        for (let cc = 0; cc < 16; cc++, seq++) {
          const save = `movl $1,result+${seq * 4}(%rip)`;
          // Explicit encodings exercise positive and negative displacements
          // without depending on which instruction the assembler shortens.
          if (seq & 1)
            body.push(`jmp check${seq}\nyes${seq}: ${save}\n jmp end${seq}\ncheck${seq}:`,
              branch(near, cc, `yes${seq}`), `end${seq}:`);
          else
            body.push(branch(near, cc, `yes${seq}`),
              `jmp end${seq}\nyes${seq}: ${save}\nend${seq}:`);
          expected.push(Number(even[cc >> 1] !== Boolean(cc & 1)));
        }
      }
      for (let cc = 0; cc < 16; ++cc)
        assert.deepEqual(new Set(expected.filter((_, i) => i % 16 === cc)), new Set([0,1]));
      body.push(`mov $1,%eax\n mov $1,%edi\n lea result(%rip),%rsi\n mov $${seq*4},%edx\n syscall`,
        `mov $37,%edi\n ${halt}`);
      const f = assemble(guest(body.join("\n"), `.bss\nresult: .skip ${seq*4}`));
      const result = await compare(f);
      assert.equal(result.status, 37);
      assert.equal(result.decoded, result.emitted);
      const values = Buffer.concat(result.output[0]);
      assert.equal(values.length, seq * 4);
      assert.deepEqual(expected.map((_, i) => values.readUInt32LE(i * 4)), expected);
    });
  }
}

test("an unmapped conditional target only faults when taken", async () => {
  for (const greater of [false, true]) {
    const f = assemble(guest(`mov $${greater ? 2 : 1},%eax
      cmp $1,%eax
      .byte 0x0f,0x87
      .long -0x100000
      mov $37,%edi
      ${halt}`));
    if (!greater) {
      assert.equal((await compare(f)).status, 37);
    } else {
      assert.equal(spawnSync(f.file, [], {timeout: 1000}).signal, "SIGSEGV");
      await assert.rejects(run(translate(f.elf).bytes, () => assert.fail("unexpected I/O")),
        WebAssembly.RuntimeError);
    }
  }
});
