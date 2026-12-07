// Binary fixture construction only. The independent oracle executes these
// standard Wasm bytes, not the decoded hardware configuration.
export const header = [0, 97, 115, 109, 1, 0, 0, 0];
export const ADD = 0x6a, SUB = 0x6b, AND = 0x71, OR = 0x72, XOR = 0x73;

export function uleb(n) {
  if (!Number.isInteger(n) || n < 0 || n > 0xffffffff) throw new RangeError('u32');
  const out = [];
  do {
    const payload = n & 127; n >>>= 7;
    out.push(payload | (n === 0 ? 0 : 128));
  } while (n !== 0);
  return out;
}
export function sleb(n) {
  if (!Number.isInteger(n) || n < -0x80000000 || n > 0xffffffff) throw new RangeError('i32');
  n |= 0;
  const out = [];
  for (;;) {
    const b = n & 127; n >>= 7;
    if ((n === 0 && !(b & 64)) || (n === -1 && (b & 64))) return [...out, b];
    out.push(b | 128);
  }
}
export const name = str => {
  const bytes = [...new TextEncoder().encode(str)];
  return [...uleb(bytes.length), ...bytes];
};
export const section = (id, bytes) => [id, ...uleb(bytes.length), ...bytes];
export const assemble = sections => Uint8Array.from([...header, ...sections.flat()]);
export const defaultExports = [2, ...name('step'), 0, 0, ...name('mem'), 2, 0];
export const regionBody = (pairs = []) => [
  0x20, 1, 0x20, 0, 0x28, 2, 0,
  ...pairs.flatMap(([op, imm]) => [0x41, ...sleb(imm), op]),
  0x36, 2, 0, 0x0b,
];
export function sectionsFor(code, options = {}) {
  const body = [...(options.locals ?? [0]), ...code];
  return [
    section(1, options.types ?? [1, 0x60, 2, 0x7f, 0x7f, 0]),
    section(3, options.funcs ?? [1, 0]),
    section(5, options.memory ?? [1, 1, 1, 1]),
    section(7, options.exports ?? defaultExports),
    section(10, options.bodies ?? [1, ...uleb(body.length), ...body]),
  ];
}
export const moduleWith = (code, options) => assemble(sectionsFor(code, options));
export const regionModule = pairs => moduleWith(regionBody(pairs));
