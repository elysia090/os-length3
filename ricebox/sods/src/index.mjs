/** Browser and Node use the same two functions. This adapter moves bytes;
 * neither x86 instruction selection nor guest system calls live here. */
export async function open(translatorBytes) {
  const { instance } = await WebAssembly.instantiate(translatorBytes, {});
  const wasm = instance.exports;
  return (elf, { loadBias } = {}) => {
    if (!(elf instanceof Uint8Array)) throw new TypeError("ELF bytes required");
    if (loadBias !== undefined &&
        (typeof loadBias !== "bigint" || loadBias < 0n || loadBias >= 1n << 47n))
      throw new RangeError("loadBias must be a lower-half guest address expressed as a bigint");
    const start = wasm.input(elf.length);
    if (!start) throw new RangeError("ELF exceeds input profile");
    new Uint8Array(wasm.memory.buffer, start, elf.length).set(elf);
    const size = loadBias === undefined ? wasm.translate(elf.length) : wasm.translateAt(elf.length, loadBias);
    if (!size) throw new RangeError("unsupported ELF or translation limit");
    return {
      bytes: new Uint8Array(wasm.memory.buffer, wasm.output(), size).slice(),
      decoded: wasm.decoded(),
      emitted: wasm.emitted(),
      blocks: wasm.blocks(),
      chunks: wasm.chunks(),
      indexPages: wasm.indexPages(),
      pageTables: wasm.pageTables(),
      indexScratch: wasm.indexScratch(),
      indexReserved: wasm.indexReserved(),
      segmentSearches: wasm.segmentSearches(),
      targetSteps: wasm.targetSteps(),
    };
  };
}

export async function run(programBytes, write, { argv = ["sods"], env = [], randomBytes } = {}) {
  if (typeof write !== "function") throw new TypeError("an output transport is required");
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
  let memory;
  const loaded = await WebAssembly.instantiate(programBytes, { io: {
    write(fd, offset, size) {
      const bytes = new Uint8Array(memory.buffer, offset >>> 0, size >>> 0);
      return write(fd, bytes);
    },
  } });
  // A compiled module is reusable. Only the process instance is fresh.
  const api = (loaded instanceof WebAssembly.Instance ? loaded : loaded.instance).exports;
  if (!api.maxStrings || !api.maxBytes || !api.lengths || typeof api.strings !== "function")
    throw new TypeError("expected a Sods static-process module from this build");
  memory = api.memory;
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
  const status = api.run(argv.length, env.length, total, random.getBigUint64(0, true), random.getBigUint64(8, true));
  if (status === -2) {
    const request = new RangeError("execution needs an untranslated guest entry");
    request.guestPC = BigInt.asUintN(64, api.requestedPC.value);
    throw request;
  }
  return status;
}
