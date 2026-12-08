import assert from "node:assert/strict";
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

// Set only the module's engine memory maximum, without altering any code or
// imports. Accepted growth and engine refusal both exercise the real memory.grow.
export function limitedMemory(bytes, extraPages=1) {
  const scan={at:8};const read=()=>{
    let x=0,s=0,b;do {b=bytes[scan.at++];x+=(b&127)*2**s;s+=7;}while(b&128);return x;
  };
  while(scan.at<bytes.length) {
    const start=scan.at, kind=bytes[scan.at++], len=read(), end=scan.at+len;
    if(kind!==5){scan.at=end;continue;}
    assert.equal(read(),1);assert.equal(read(),0);const pages=read();assert.equal(scan.at,end);assert.ok(pages+extraPages<128);
    return Buffer.concat([bytes.subarray(0,start),Buffer.from([5,4,1,1,pages,pages+extraPages]),bytes.subarray(end)]);
  }
  throw new Error("missing process memory");
}
