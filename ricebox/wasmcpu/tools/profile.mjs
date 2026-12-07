// Frontend for the declared 1R1W map region, not a general Wasm interpreter.
export const PAGE_BYTES = 65536;
export const PAGE_WORDS = PAGE_BYTES / 4;
const NOP = 0x01;

export class ProfileError extends Error {
  constructor(kind, message) {
    super(message);
    this.name = 'ProfileError';
    this.kind = kind;
  }
}
const fail = (kind, message) => { throw new ProfileError(kind, message); };
const requireProfile = (ok, message) => {
  if (!ok) fail('unsupported', message);
};

class Reader {
  constructor(bytes, start = 0, end = bytes.length) {
    this.bytes = bytes;
    this.pos = start;
    this.end = end;
  }
  get remaining() { return this.end - this.pos; }
  byte() {
    if (!this.remaining) fail('invalid', 'unexpected end of binary at byte ' + this.pos);
    return this.bytes[this.pos++];
  }
  slice(size) {
    if (size > this.remaining) fail('invalid', 'declared length exceeds bounds at byte ' + this.pos);
    this.pos += size;
    return new Reader(this.bytes, this.pos - size, this.pos);
  }
  done(context) {
    if (this.remaining) fail('invalid', 'unconsumed bytes in ' + context);
  }
  // The Wasm binary accepts padded LEBs. Return raw bits for both unsigned
  // operands and signed i32.const, but never consume more than five bytes.
  leb(signed = false) {
    let word = 0;
    for (let n = 0; n < 5; n++) {
      const b = this.byte(), payload = b & 127;
      if (n === 4 && (signed ? (payload > 7 && payload < 120) : payload > 15))
        fail('invalid', 'out-of-range LEB32 at byte ' + (this.pos - 1));
      word |= payload << (7 * n);
      if (!(b & 128)) {
        if (signed && n < 4 && (b & 64)) word |= -1 << (7 * (n + 1));
        return word >>> 0;
      }
    }
    fail('invalid', 'unterminated LEB32');
  }
  name() {
    const raw = this.slice(this.leb());
    return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
      .decode(raw.bytes.subarray(raw.pos, raw.end));
  }
}

function typeSection(s) {
  requireProfile(s.leb() === 1 && s.byte() === 0x60 && s.leb() === 2 &&
    s.byte() === 0x7f && s.byte() === 0x7f && s.leb() === 0,
  'step must use the sole function type (i32,i32) -> ()');
}
function functionSection(s) {
  requireProfile(s.leb() === 1 && s.leb() === 0, 'expected one defined function of type 0');
}
function memorySection(s) {
  requireProfile(s.leb() === 1 && s.byte() === 1 && s.leb() === 1 && s.leb() === 1,
    'expected one defined nonshared memory32 with initial and maximum size of one page');
}
function exportSection(s) {
  requireProfile(s.leb() === 2, 'expected exactly two exports: step and mem');
  const names = new Set();
  for (let i = 0; i < 2; i++) {
    const name = s.name(), kind = s.byte(), index = s.leb();
    requireProfile(index === 0 && ((name === 'step' && kind === 0) || (name === 'mem' && kind === 2)),
      'exports must be step (function 0) and mem (memory 0)');
    names.add(name);
  }
  requireProfile(names.size === 2, 'expected both step and mem');
}

function codeSection(s) {
  requireProfile(s.leb() === 1, 'expected one function body');
  const code = s.slice(s.leb());
  const localGroups = code.leb();
  for (let g = 0; g < localGroups; g++) {
    requireProfile(code.leb() === 0, 'step may not declare additional locals');
    // Empty groups of MVP numeric value types add no locals.
    requireProfile([0x7f, 0x7e, 0x7d, 0x7c].includes(code.byte()),
      'zero-count local groups must use an MVP numeric value type');
  }
  requireProfile(code.byte() === 0x20 && code.leb() === 1 &&
                 code.byte() === 0x20 && code.leb() === 0,
    'step must begin with local.get 1; local.get 0');
  requireProfile(code.byte() === 0x28 && code.leb() === 2 && code.leb() === 0,
    'expected i32.load with alignment exponent 2, default memory and zero offset');

  const config = [];
  let opcode = code.byte();
  while (opcode === 0x41) { // i32.const
    requireProfile(config.length < 2, 'expected at most two constant/ALU pairs');
    const immediate = code.leb(true);
    opcode = code.byte();
    requireProfile([0x6a, 0x6b, 0x71, 0x72, 0x73].includes(opcode),
      'i32.const must be followed by i32.add/sub/and/or/xor');
    config.push({ opcode, immediate });
    opcode = code.byte();
  }
  requireProfile(opcode === 0x36 && code.leb() === 2 && code.leb() === 0,
    'expected i32.store with alignment exponent 2, default memory and zero offset');
  requireProfile(code.byte() === 0x0b, 'expected end immediately after i32.store');
  code.done('step body');
  while (config.length < 2) config.push({ opcode: NOP, immediate: 0 });
  return config;
}

export function loadProfile(input) {
  if (!(input instanceof Uint8Array)) throw new TypeError('expected Wasm bytes (Uint8Array)');
  // Validate exactly the bytes we will parse, not caller-owned mutable storage.
  const bytes = new Uint8Array(input);
  if (!WebAssembly.validate(bytes)) {
    try { new WebAssembly.Module(bytes); }
    catch (e) { if (e instanceof WebAssembly.CompileError) fail('invalid', e.message); throw e; }
    fail('invalid', 'engine rejected the WebAssembly binary');
  }

  const r = new Reader(bytes);
  requireProfile([0, 97, 115, 109, 1, 0, 0, 0].every(b => r.byte() === b),
    'expected a standard WebAssembly v1 module');
  const handlers = new Map([[1, typeSection], [3, functionSection], [5, memorySection],
                            [7, exportSection], [10, codeSection]]);
  const seen = new Set();
  let config;
  while (r.remaining) {
    const id = r.byte(), s = r.slice(r.leb());
    if (id === 0) continue; // Validated custom metadata cannot affect the region.
    requireProfile(handlers.has(id), 'unsupported module section ' + id);
    if (seen.has(id)) fail('invalid', 'duplicate section ' + id);
    seen.add(id);
    const value = handlers.get(id)(s);
    if (id === 10) config = value;
    s.done('section ' + id);
  }
  for (const id of handlers.keys()) requireProfile(seen.has(id), 'missing required section ' + id);
  return config;
}

export function configHex(config) {
  // Text words are opcode[39:32] followed by raw immediate[31:0].
  return config.map(({ opcode, immediate }) =>
    opcode.toString(16).padStart(2, '0') + immediate.toString(16).padStart(8, '0') + '\n').join('');
}

export function admitsRegion(src, dst, count) {
  const isU32 = x => Number.isInteger(x) && x >= 0 && x <= 0xffffffff;
  if (![src, dst, count].every(isU32)) return false;
  if (count === 0) return true; // No Wasm calls, alignment checks or RAM requests.
  if (count > PAGE_WORDS || src % 4 || dst % 4) return false;

  // Exact mathematical ends, not i32 addition or truncated hardware indices.
  const bytes = 4 * count, srcEnd = src + bytes, dstEnd = dst + bytes;
  if (srcEnd > PAGE_BYTES || dstEnd > PAGE_BYTES) return false;

  // If read i aliases write j then i - j = delta. For a prior store to be
  // visible at read edge 1+i it must commit strictly before that edge
  // (write edge 3+j). delta=1 reads stale data, delta=2 would require a
  // specified write-first RAM. Neither alias exists when delta >= count.
  const delta = (dst - src) / 4;
  return !(0 < delta && delta <= 2 && delta < count);
}
