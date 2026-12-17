import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { cases, dataAddress, entry, maxBudget, previousPc, recordBytes, result, seeds } from "./inputs.mjs";
import { nativeCase } from "./native.mjs";
import { checkShape } from "./shape.mjs";

const mode = process.env.SODS_REGISTER_LOOP_ORACLE ?? "portable";
assert.ok(["portable", "native-linux"].includes(mode), "unknown register-loop oracle mode");
function expectedDigests(text) {
  const lines = text.split(/\r?\n/);
  if (lines.at(-1) === "") lines.pop();
  assert.equal(lines.length, cases.length);
  return lines.map((line, i) => {
    const match = /^([0-9a-f]{64})  ([a-z]+)$/.exec(line);
    assert.ok(match && match[2] === cases[i], "invalid native digest row " + i);
    return match[1];
  });
}
const text = readFileSync(new URL("./expected.sha256", import.meta.url), "utf8");
// Compare every actual state digest under BOTH line-ending spellings. Do
// not trim the digest or label: only the record delimiter is portable.
const expected = ["\n", "\r\n"].map(end => expectedDigests(text.replace(/\r?\n/g, end)));
const rows = readFileSync(0, "utf8").trim().split(/\r?\n/);
assert.equal(rows.length, cases.length);
const frame = 64, cpu = 256, little = true;
let prefixes = 0, nativePrefixes = 0, zeroBudgets = 0;
const signatures = new Map(), carryAndSign = new Set();
const nonzeroConditionBits = new Set(), zeroConditionBits = new Set(), incCarry = new Set(), decCarry = new Set();

for (const [id, row] of rows.entries()) {
  const [index, program, compiled] = row.split(" ");
  assert.equal(Number(index), id);
  const name = cases[id], load = name === "memory";
  const guest = Buffer.from(program, "hex"), wasm = Buffer.from(compiled, "hex");
  const native = mode === "native-linux" ? nativeCase(name) : undefined;
  if (native) assert.deepEqual(guest, native.guest, "GNU as encoding: " + name);
  const module = new WebAssembly.Module(wasm);
  assert.deepEqual(WebAssembly.Module.exports(module), [{ kind: "function", name: "run" }]);
  const imports = [{ module: "engine", kind: "memory", name: "memory" }];
  if (load) imports.push({ module: "engine", kind: "function", name: "read" });
  assert.deepEqual(WebAssembly.Module.imports(module), imports);
  checkShape(wasm, load);
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 1 });
  const view = new DataView(memory.buffer), bytes = Buffer.from(memory.buffer);
  let reads = 0;
  const engine = { memory };
  if (load) engine.read = (_state, address, width, out) => {
    assert.equal(address, dataAddress); assert.equal(width, 8); ++reads;
    view.setBigUint64(out, 7n, little); return 1;
  };
  const { run } = new WebAssembly.Instance(module, { engine }).exports;
  const hash = createHash("sha256"), directions = [];
  for (const [j, seed] of seeds(load).entries()) {
    let prevFlags = 0n;
    // The generic raw export does not promise empty-frame preservation.
    for (let budget = load ? 1 : 0; budget <= maxBudget; ++budget) {
      bytes.fill(0x5c); reads = 0;
      view.setUint32(frame, cpu, little); view.setUint32(frame + 4, 2048, little);
      view.setBigUint64(frame + 16, previousPc, little);
      bytes.set(seed.subarray(0, 128), cpu); view.setBigUint64(cpu + 128, entry, little);
      bytes.set(seed.subarray(128), cpu + 136);
      const before = budget === 0 ? Buffer.from(bytes) : null;
      const retired = run(frame, budget);
      assert.ok(Number.isInteger(retired) && retired >= 0 && retired <= budget);
      assert.equal(reads, load ? Math.ceil(retired / 9) : 0);
      if (before) {
        assert.equal(retired, 0); assert.deepEqual(bytes, before, "empty prefix changed a valid frame");
        assert.equal(view.getBigUint64(frame + 16, little), previousPc); ++zeroBudgets;
      }
      const record = Buffer.alloc(recordBytes);
      bytes.copy(record, 0, cpu, cpu + 144); bytes.copy(record, 144, frame + 16, frame + 24);
      const snap = result(record, retired); hash.update(snap); ++prefixes;
      if (native) {
        assert.deepEqual(snap, native.traces[j][budget], `${name}, seed ${j}, budget ${budget}`);
        ++nativePrefixes;
      }
      const pc = record.readBigUInt64LE(128), flags = record.readBigUInt64LE(136);
      for (const mask of [1n, 4n, 16n, 64n, 128n, 2048n]) {
        (flags & mask ? nonzeroConditionBits : zeroConditionBits).add(mask);
      }
      if (budget === 2 || budget === 7) {
        assert.equal(flags & 1n, prevFlags & 1n, "INC/DEC must preserve CF");
        (budget === 2 ? incCarry : decCarry).add(flags & 1n);
      }
      if (budget === 7 || budget === 8) assert.equal(record.readBigUInt64LE(12 * 8), seed.readBigUInt64LE(12 * 8));
      if (budget === 8) carryAndSign.add(Number(flags & 1n) * 2 + Number((flags >> 7n) & 1n));
      if (budget === 9) {
        assert.ok(pc === entry || pc === entry + BigInt(guest.length)); directions.push(Number(pc === entry));
      }
      prevFlags = flags;
    }
  }
  assert.equal(directions.length, 10);
  assert.equal(new Set(directions).size, 2, name + " must exercise taken and fallthrough");
  if (!load) {
    const signature = directions.join("");
    assert.ok(!signatures.has(signature), name + " duplicates the decision pattern for " + signatures.get(signature));
    signatures.set(signature, name);
  }
  const actual = hash.digest("hex");
  for (const digests of expected) assert.equal(actual, digests[id], "native state digest: " + name);
}
assert.equal(nonzeroConditionBits.size, 6); assert.equal(zeroConditionBits.size, 6);
assert.equal(incCarry.size, 2); assert.equal(decCarry.size, 2);
assert.equal(signatures.size, 16);
assert.ok(carryAndSign.has(1) && carryAndSign.has(2), "CMP must produce both CF!=SF combinations");
assert.equal(zeroBudgets, 16 * 10);
assert.equal(prefixes, 16 * 10 * 29 + 10 * 28);
console.log(`register loop: ${prefixes} Wasm prefixes matched LF/CRLF native digests; 16 distinct branch signatures; ${zeroBudgets} untouched frames; ${nativePrefixes} live Linux CPU comparisons (${mode}).`);
