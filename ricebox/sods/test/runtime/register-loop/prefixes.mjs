import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { checkCutShape } from "./shape.mjs";

const entry = 0x50_0000n, previous = entry - 4n;
const frame = 64, cpu = 256;
const max = (1n << 64n) - 1n, sign = 1n << 63n;
const arithmetic = 0x8d5n, initialFlags = 0xad7n;

function addOne(value, flags) {
  const result = (value + 1n) & max;
  let parity = 0n;
  for (let bit = 0n; bit < 8n; bit++) parity ^= (result >> bit) & 1n;
  return [result,
    (flags & ~arithmetic) |
    (value === max ? 1n : 0n) |
    (parity === 0n ? 4n : 0n) |
    ((value & 15n) === 15n ? 16n : 0n) |
    (result === 0n ? 64n : 0n) |
    (result & sign ? 128n : 0n) |
    (value === sign - 1n ? 2048n : 0n)];
}

function expected(count, budget, value) {
  const branch = entry + BigInt(4 * (count - 1));
  const end = branch + 6n;
  let pc = entry, last = previous, flags = initialFlags, retired = 0;
  while (retired < budget && pc !== end) {
    last = pc;
    if (pc === branch) pc = flags & 64n ? end : entry;
    else {
      [value, flags] = addOne(value, flags);
      pc += 4n;
    }
    retired++;
  }
  return [value, pc, flags, last, retired];
}

const rows = readFileSync(0, "utf8").trim().split("\n");
assert(rows.length >= 64); // Exercise both sides of the former 64-instruction seam.
let checks = 0;
for (const [index, row] of rows.entries()) {
  const [length, encoded] = row.split(" ");
  const count = index + 2;
  assert.equal(Number(length), count);
  const wasm = Buffer.from(encoded, "hex");
  const module = new WebAssembly.Module(wasm);
  checkCutShape(wasm, count-1);
  assert.deepEqual(WebAssembly.Module.imports(module),
    [{ module: "engine", kind: "memory", name: "memory" }]);
  const memory = new WebAssembly.Memory({ initial: 1, maximum: 1 });
  const view = new DataView(memory.buffer);
  const guest = new WebAssembly.Instance(module, { engine: { memory } }).exports.run;
  // Reach zero on the last ADD in one seed, cross the signed boundary in the
  // other. Full, partial and empty grants must agree with the scalar trace.
  for (const value of [max - BigInt(count - 2), sign - 1n - BigInt(count - 2)]) {
    for (let budget = 0; budget <= 2 * count + 1; budget++) {
      view.setUint32(frame, cpu, true);
      view.setBigUint64(frame + 16, previous, true);
      view.setBigUint64(cpu, value, true);
      view.setBigUint64(cpu + 128, entry, true);
      view.setBigUint64(cpu + 136, initialFlags, true);
      view.setBigUint64(cpu + 15 * 8, 0x1234n, true);
      const retired = guest(frame, budget);
      const get = address => view.getBigUint64(address, true);
      assert.deepEqual([get(cpu), get(cpu + 128), get(cpu + 136), get(frame + 16), retired],
        expected(count, budget, value), `length ${count}, budget ${budget}, value ${value}`);
      assert.equal(get(cpu + 15 * 8), 0x1234n);
      checks++;
    }
  }
}
console.log(`register loop: ${checks} real Wasm prefixes and branch transitions.`);
