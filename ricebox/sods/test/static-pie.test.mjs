import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import test from "node:test";
import { run } from "../src/index.mjs";
import { assemble, principal, translate } from "./native-oracle.mjs";

const file = assemble(readFileSync(new URL("static-pie.s", import.meta.url), "utf8"),
  undefined, ["-pie", "--no-dynamic-linker", "-z", "now"]);
const elf = file.elf, ph = Number(elf.readBigUInt64LE(32));
const phdrs = Array.from({ length: elf.readUInt16LE(56) }, (_, i) => ph + 56 * i);
const dynamic = phdrs.find(i => elf.readUInt32LE(i) === 2);
const start = Number(elf.readBigUInt64LE(dynamic + 8)), end = start + Number(elf.readBigUInt64LE(dynamic + 32));
const tags = Array.from({ length: (end - start) / 16 }, (_, i) => start + 16 * i);

test("static PIE relocates itself from original bytes at two guest placements", async () => {
  assert.equal(elf.readUInt16LE(16), 3);
  assert.ok(!phdrs.some(i => elf.readUInt32LE(i) === 3));
  const native = spawnSync(file.file, [], { env: {}, timeout: 1000 });
  assert.ifError(native.error);
  assert.equal(native.status, 37);
  assert.equal(native.stdout.toString(), "pie\n");
  const input = Buffer.from(elf);
  const results = [];
  for (const opts of [undefined, { loadBias: 0x100400000n }, { loadBias: 0x123400000000n }]) {
    const p = translate(elf, opts), output = [];
    const status = await run(p.bytes, (fd, bytes) => {
      assert.equal(fd, 1);
      output.push(Buffer.from(bytes));
      return bytes.length;
    });
    assert.equal(status, native.status);
    assert.deepEqual(Buffer.concat(output), native.stdout);
    assert.equal(p.decoded, p.emitted);
    results.push(p);
  }
  assert.equal(results[0].decoded, results[1].decoded);
  assert.equal(results[1].decoded, results[2].decoded);
  assert.notDeepEqual(results[1].bytes, results[2].bytes);
  assert.deepEqual(elf, input);
});

test("PIE admission rejects an external loader, dependencies and invalid placements explicitly", () => {
  const rejects = mutate => { const b = Buffer.from(elf); mutate(b); assert.throws(() => translate(b), RangeError); };
  rejects(b => b.writeUInt32LE(3, dynamic)); // PT_INTERP
  const nonFlag = tags.find(i => elf.readBigUInt64LE(i) === 5n);
  rejects(b => b.writeBigUInt64LE(1n, nonFlag)); // DT_NEEDED
  const flag = tags.find(i => elf.readBigUInt64LE(i) === 0x6ffffffbn);
  rejects(b => b.writeBigUInt64LE(0n, flag + 8)); // DSO, not this PIE profile
  rejects(b => b.writeBigUInt64LE(0x6ffffffbn, nonFlag)); // two DT_FLAGS_1 entries
  rejects(b => {
    for (const i of tags) if (b.readBigUInt64LE(i) === 0n) b.writeBigUInt64LE(21n, i);
  });
  rejects(b => b.writeBigUInt64LE(BigInt(start + 1), dynamic + 8)); // not the loaded DT table
  for (const loadBias of [0n, 0x10000001n, 0x00007fffffc00000n, 1n << 47n, -4096n, 1n << 64n, 4096])
    assert.throws(() => translate(elf, { loadBias }), RangeError);
  assert.throws(() => translate(principal.elf, { loadBias: 0x10000n }), RangeError); // ET_EXEC is fixed
});
