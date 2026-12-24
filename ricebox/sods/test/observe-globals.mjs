import assert from "node:assert/strict";
// Name guest registers for a fixture to read at a trap: 0 to 15 are the GPRs
// and 16 is RFLAGS. The module already exports each one, so this only adds a
// second name to its export section. No instruction changes.
export function observeGlobals(bytes, registers) {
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
    const count = read(r), first = r.at, global = new Map();
    for (let i = 0; i < count; i++) {
      const size = read(r), name = Buffer.from(bytes.subarray(r.at, r.at += size)).toString();
      const type = bytes[r.at++], index = read(r);
      if (type === 3) global.set(name, index);
    }
    const exports = [...encode(count + registers.length), ...bytes.subarray(first, end)];
    for (const [name, register] of registers) {
      const label = Buffer.from(name), index = global.get(register === 16 ? "rflags" : `g${register}`);
      assert.notEqual(index, undefined, `guest register ${register} is not exported`);
      exports.push(...encode(label.length), ...label, 3, ...encode(index));
    }
    return Buffer.concat([bytes.subarray(0, start), Uint8Array.of(7, ...encode(exports.length)),
      Uint8Array.from(exports), bytes.subarray(end)]);
  }
  throw new Error("missing guest export section");
}
