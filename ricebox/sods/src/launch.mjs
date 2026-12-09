/* The static ELF ABI is identical regardless of who will service a syscall. */
export function captureInputs({ argv = ["sods"], env = [], randomBytes } = {}) {
  if (!Array.isArray(argv) || !Array.isArray(env)) throw new TypeError("argv and env must be arrays");
  // Snapshot explicit replay bytes before yielding; never cache a production seed.
  if (randomBytes !== undefined) {
    if (!(randomBytes instanceof Uint8Array) || randomBytes.byteLength !== 16)
      throw new TypeError("process entropy must be exactly 16 bytes");
    randomBytes = new Uint8Array(randomBytes);
  } else {
    const provider = globalThis.crypto;
    if (typeof provider?.getRandomValues !== "function")
      throw new Error("secure process entropy unavailable");
    randomBytes = provider.getRandomValues(new Uint8Array(16));
  }
  return {argv, env, randomBytes};
}

export function enter(api, {argv, env, randomBytes}) {
  if (!api.maxStrings || !api.maxBytes || !api.lengths || typeof api.strings !== "function")
    throw new TypeError("expected a Sods static-process module from this build");
  const memory = api.memory;
  if (!argv.length || argv.length + env.length > api.maxStrings.value)
    throw new RangeError("process input needs argv[0] and an in-profile vector length");
  const limit = api.maxBytes.value;
  const encoder = new TextEncoder(), strings = [];
  let total = 0;
  for (const s of [...argv, ...env]) {
    if (typeof s !== "string" && !(s instanceof Uint8Array))
      throw new TypeError("process strings must be text or bytes");
    if (s.length >= limit - total) throw new RangeError("process strings exceed input capacity");
    // Text is encoded once. Callers with Unix byte strings need not make
    // a UTF-8 round-trip; their original bytes are copied into the instance.
    const b = typeof s === "string" ? encoder.encode(s) : s;
    if (b.includes(0)) throw new TypeError("process strings cannot contain NUL");
    total += b.length + 1;
    if (total > limit) throw new RangeError("process strings exceed input capacity");
    strings.push(b);
  }
  const bytes = new Uint8Array(memory.buffer);
  const lengths = new DataView(memory.buffer, api.lengths.value, strings.length * 4);
  let cursor = api.strings(total);
  for (let i = 0; i < strings.length; ++i) {
    const b = strings[i];
    lengths.setUint32(i * 4, b.length, true);
    bytes.set(b, cursor);
    cursor += b.length + 1;
  }
  const random = new DataView(randomBytes.buffer, randomBytes.byteOffset, 16);
  return api.run(argv.length, env.length, total, random.getBigUint64(0, true), random.getBigUint64(8, true));
}
