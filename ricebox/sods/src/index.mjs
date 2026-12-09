import { captureInputs, enter } from "./launch.mjs";
import { Image } from "./image.mjs";

// Read the actual view slots (including Buffer/subclasses), never caller
// getters. Ordinary, non-shared backing cannot change during synchronous
// admission: there is no yield, user callback, or retained source view.
const typed=Object.getPrototypeOf(Uint8Array.prototype);
const slot=name=>Object.getOwnPropertyDescriptor(typed,name).get;
const bufferSlot=slot("buffer"),offsetSlot=slot("byteOffset"),lengthSlot=slot("byteLength");
const ordinaryLength=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,"byteLength").get;
function sourceView(elf) {
  if (!(elf instanceof Uint8Array)) throw new TypeError("ELF bytes required");
  const buffer=bufferSlot.call(elf);
  // The ordinary ArrayBuffer getter rejects SharedArrayBuffer across realms.
  ordinaryLength.call(buffer);
  return new Uint8Array(buffer,offsetSlot.call(elf),lengthSlot.call(elf)); // rejects detached
}
function transfer(wasm,source,count) {
  if (count<0) throw new RangeError("unsupported ELF or translation limit");
  const memory=wasm.memory.buffer, plan=new DataView(memory,wasm.sourceRequests(),12*count);
  for (let i=0;i<12*count;i+=12) {
    const from=plan.getUint32(i,true), n=plan.getUint32(i+4,true), to=plan.getUint32(i+8,true);
    new Uint8Array(memory,to,n).set(source.subarray(from,from+n));
  }
}

/** Browser and Node use the same two functions. This adapter moves bytes;
 * neither x86 instruction selection nor guest system calls live here. */
export async function open(translatorBytes, { profile = "standalone" } = {}) {
  if (profile !== "standalone" && profile !== "userspace") throw new TypeError("unknown process profile");
  const factory = translatorBytes instanceof WebAssembly.Module
    ? translatorBytes : await WebAssembly.compile(translatorBytes);
  let scratch;
  return (elf, { loadBias } = {}) => {
    const source=sourceView(elf);
    if (source.byteLength>0xffffffff) throw new RangeError("ELF exceeds wasm32 file offsets");
    if (loadBias !== undefined &&
        (typeof loadBias !== "bigint" || loadBias < 0n || loadBias >= 1n << 64n))
      throw new RangeError("loadBias must be an unsigned 64-bit address expressed as a bigint");
    const wasm = scratch ??= new WebAssembly.Instance(factory).exports;
    const start=wasm.sourceHeader(source.byteLength);
    if (!start) throw new RangeError("unsupported ELF or translation limit");
    new Uint8Array(wasm.memory.buffer,start,64).set(source.subarray(0,64));
    transfer(wasm,source,wasm.programHeaders(loadBias ?? 0n,Number(loadBias!==undefined)));
    transfer(wasm,source,wasm.loadSegments());
    const size=profile === "userspace" ? wasm.translateUserspace() : wasm.translate();
    if (!size) throw new RangeError("unsupported ELF or translation limit");
    const bytes = new Uint8Array(wasm.memory.buffer, wasm.output(), size).slice();
    const linker = wasm.canLink() ? wasm : null;
    if (linker) scratch = null; // This image retains its own immutable source, bias and index.
    return new Image(bytes, linker, {
      source: Object.freeze({transferred:wasm.sourceCopied(), staged:wasm.sourceStaged(),
        headers:wasm.sourceHeaders(), ranges:wasm.sourceRanges(), mapped:wasm.sourceMapped(), zero:wasm.sourceZero(),
        reserved:wasm.sourceReserved()}),
      decoded: wasm.decoded(),
      emitted: wasm.emitted(),
      blocks: wasm.blocks(),
      frontier: wasm.frontier(),
      chunks: wasm.chunks(),
      indexPages: wasm.indexPages(),
      pageTables: wasm.pageTables(),
      indexScratch: wasm.indexScratch(),
      indexReserved: wasm.indexReserved(),
      segmentSearches: wasm.segmentSearches(),
      targetSteps: wasm.targetSteps(),
    }, profile);
  };
}

// A Wasm table takes typed Wasm functions, not bare JS functions. This
// import/re-export module is the entire physical adapter; it has no code,
// memory, access to a process, or clock policy. WAT: (module
//   (import "p" "now" (func $now (result i64))) (export "now" (func $now))).
let clockSignature, ordinaryClock;
function clockPort(read) {
  clockSignature ??= new WebAssembly.Module(Uint8Array.of(
    0,97,115,109, 1,0,0,0,
    1,5,1,0x60,0,1,0x7e,
    2,9,1,1,112,3,110,111,119,0,0,
    7,7,1,3,110,111,119,0,0));
  return new WebAssembly.Instance(clockSignature, {p:{now() {
    const ms = read();
    if (!Number.isSafeInteger(ms)) throw new TypeError("clock must return safe integer UTC milliseconds");
    return BigInt(ms);
  }}}).exports.now;
}

export async function run(programBytes, write, options = {}) {
  const {realtimeMilliseconds} = options;
  if (realtimeMilliseconds !== undefined && typeof realtimeMilliseconds !== "function")
    throw new TypeError("realtimeMilliseconds must be a synchronous clock");
  if (typeof write !== "function") throw new TypeError("an output transport is required");
  const inputs = captureInputs(options);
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
  if (api.sysret) throw new TypeError("external userspace images need a syscall owner");
  memory = api.memory;
  if (api.realtime) api.realtime.set(0, realtimeMilliseconds === undefined
    ? ordinaryClock ??= clockPort(() => Date.now()) : clockPort(realtimeMilliseconds));
  const resume = image?.connect(api);
  let status = enter(api, inputs);
  while (status === -2 && resume) status = await resume();
  if (status === -2) {
    const request = new RangeError("execution needs an untranslated guest entry");
    request.guestPC = BigInt.asUintN(64, api.requestedPC.value);
    throw request;
  }
  return status;
}
