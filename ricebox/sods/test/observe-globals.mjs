// Observe the original register values at a trap without changing any
// instruction, initializing extra globals, or extending the product API.
// Only the export section of this already emitted module is rewritten.
export function observeGlobals(bytes, globals) {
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
    const exports = [...encode(count + globals.length), ...bytes.subarray(r.at, end)];
    for (const [name, index] of globals) {
      const label = Buffer.from(name);
      exports.push(...encode(label.length), ...label, 3, ...encode(index));
    }
    return Buffer.concat([bytes.subarray(0, start), Uint8Array.of(7, ...encode(exports.length)),
      Uint8Array.from(exports), bytes.subarray(end)]);
  }
  throw new Error("missing guest export section");
}
