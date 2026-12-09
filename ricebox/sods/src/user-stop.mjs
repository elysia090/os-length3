const U64 = 1n << 64n;
function word(value) { return typeof value === "bigint" && value >= 0n && value < U64; }
const unsigned = value => BigInt.asUintN(64, value);

/** No instance, raw physical offset, or writable guest-memory alias leaves a
 * stop. The kernel can retain copied bytes, but not access to a retired stop. */
export function memoryAt(api, check, permitted) {
  function offset(va, size, permission) {
    check();
    if (!word(va) || !Number.isSafeInteger(size) || size < 0 || size > 0xffffffff)
      throw new RangeError("invalid user memory span");
    return api.address(va, BigInt(size), permission);
  }
  function span(va, size, permission) {
    const at = offset(va, size, permission);
    if (!size) return new Uint8Array(0);
    if (at === -1) throw new RangeError("unmapped user memory span");
    return new Uint8Array(api.memory.buffer, at >>> 0, size);
  }
  return Object.freeze({
    check,
    prefix(va, size, access) {
      const permission = access === "read" ? 4 : access === "write" ? 2 : 0;
      if (!permission) throw new TypeError("invalid user memory access");
      check();
      if (!word(va) || !Number.isSafeInteger(size) || size < 0 || size > 0xffffffff) throw new RangeError("invalid user memory span");
      const allows = n => permitted ? permitted(va, n, access) : offset(va, n, permission) !== -1;
      if (allows(size)) return size;
      // Full-span (ordinary) transfers take one lookup. Only an edge searches
      // for a short copy within the same guest mapping.
      let lo = 0, hi = size;
      while (lo < hi) {
        const n = lo + Math.ceil((hi - lo) / 2);
        if (allows(n)) lo = n; else hi = n - 1;
      }
      return lo;
    },
    copyIn(va, size) { return span(va, size, 4).slice(); },
    copyOut(va, bytes) {
      if (!(bytes instanceof Uint8Array)) throw new TypeError("user copy requires bytes");
      span(va, bytes.byteLength, 2).set(bytes);
    },
  });
}

/* One process stop, including all its memory authority, is consumed once.
   A register delta belongs to the successful syscall return, never a free
   write to running registers. */
export function syscallStop(api, memory, resume, context) {
  let live = true;
  function check() { if (!live) throw new Error("process stop already consumed"); }
  function take() { check(); live = false; }
  function resultWord(result) {
    if (typeof result !== "bigint" || result < -(1n << 63n) || result >= U64)
      throw new RangeError("syscall result must fit in one guest word");
    return result;
  }
  const regs = [api.g7, api.g6, api.g2, api.g10, api.g8, api.g9];
  return Object.freeze({
    kind: "syscall", number: unsigned(api.g0.value), args: Object.freeze(regs.map(reg => unsigned(reg.value))),
    nextPC: unsigned(api.g1.value), fsBase: unsigned(api.g21.value), memory: memory(check),
    ...(context ? {
      context(result) {check(); return context.capture(resultWord(result));},
      enter(state) {check();const restore=context.prepare(state);take();return context.enter(restore);},
      discard() {take();},
    } : {}),
    resume(result, {fsBase} = {}) {
      resultWord(result);
      if (fsBase !== undefined && !word(fsBase)) throw new RangeError("FS base must fit in one guest word");
      take();
      if (fsBase !== undefined) api.g21.value = fsBase;
      return resume(result);
    },
    exit(code) {
      if (!Number.isInteger(code) || code < 0 || code > 255) throw new RangeError("invalid exit status");
      take(); return Object.freeze({kind: "exit", status: code});
    },
  });
}
