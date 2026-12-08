import { Image } from "./image.mjs";

/** Browser and Node use the same two functions. This adapter moves bytes;
 * neither x86 instruction selection nor guest system calls live here. */
export async function open(translatorBytes) {
  const factory = translatorBytes instanceof WebAssembly.Module
    ? translatorBytes : await WebAssembly.compile(translatorBytes);
  let scratch;
  return (elf, { loadBias } = {}) => {
    if (!(elf instanceof Uint8Array)) throw new TypeError("ELF bytes required");
    if (typeof SharedArrayBuffer !== "undefined" && elf.buffer instanceof SharedArrayBuffer)
      throw new TypeError("ELF input must not be shared with another thread");
    if (loadBias !== undefined &&
        (typeof loadBias !== "bigint" || loadBias < 0n || loadBias >= 1n << 47n))
      throw new RangeError("loadBias must be a lower-half guest address expressed as a bigint");
    const wasm = scratch ??= new WebAssembly.Instance(factory).exports;
    const start = wasm.input(elf.length);
    if (!start) throw new RangeError("ELF exceeds input profile");
    new Uint8Array(wasm.memory.buffer, start, elf.length).set(elf);
    const size = loadBias === undefined ? wasm.translate(elf.length) : wasm.translateAt(elf.length, loadBias);
    if (!size) throw new RangeError("unsupported ELF or translation limit");
    const bytes = new Uint8Array(wasm.memory.buffer, wasm.output(), size).slice();
    const linker = wasm.canLink() ? wasm : null;
    if (linker) scratch = null; // This image retains its own immutable source, bias and index.
    return new Image(bytes, linker, {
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
    });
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
  const image = programBytes instanceof Image ? programBytes : null;
  const loaded = await WebAssembly.instantiate(image ? await image.module() : programBytes, { io: {
    write(fd, offset, size) {
      const bytes = new Uint8Array(memory.buffer, offset >>> 0, size >>> 0);
      const accepted = write(fd, bytes);
      // Validate at the physical transport boundary, before Wasm coerces to i32.
      if (!Number.isInteger(accepted) || accepted < -0x80000000 || accepted > bytes.length)
        throw new RangeError("output transport must return a signed i32 byte count ≤ the offer, or a negative error");
      return accepted;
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
  const resume = image?.connect(api);
  let status = api.run(argv.length, env.length, total, random.getBigUint64(0, true), random.getBigUint64(8, true));
  while (status === -2 && resume) status = await resume();
  if (status === -2) {
    const request = new RangeError("execution needs an untranslated guest entry");
    request.guestPC = BigInt.asUintN(64, api.requestedPC.value);
    throw request;
  }
  return status;
}
