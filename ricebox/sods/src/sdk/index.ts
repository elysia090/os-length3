import type {EngineExports} from './abi.ts';
import type {Bytes, CompilerInput, OutputSink, RunOptions, SourceOptions} from './contracts.ts';
import type {DirectoryFactory, PreparationCache, PreparationProfile} from './learning.ts';
import {attach, instantiate, residentExports, STOP} from './engine.ts';
import {recordCompilation} from './work.ts';
import {observeOutput, runProcess} from './launch.ts';
import {programImage, imageState, type EntryWork, type ProgramImage, type ProgramOrigin} from './image.ts';
import {directoryFactory, learningCache, preparationProfile} from './learning.ts';
import {captureInputs, namespaceInput} from './input.ts';

export type {CompilerInput, InputFile, OutputSink, RunOptions, SourceOptions} from './contracts.ts';
export type {ProgramImage} from './image.ts';
export type ElfRunner = (elf: Uint8Array, write: OutputSink, options?: RunOptions) => Promise<number>;
export type ImageCompiler = (elf: Uint8Array, options?: SourceOptions) => ProgramImage;

/** Compile the engine once. Each call starts a fresh process from the supplied ELF. */
export async function createElfRunner(compilerBytes: CompilerInput): Promise<ElfRunner> {
  const module = await compileResident(compilerBytes);
  const makeDirectory = directoryFactory(module);

  return async function runElf(elf, write, options = {}) {
    const {realtimeMilliseconds, inputs} = runOptions(write, options);
    const parsed = sourceOptions(elf, options);
    const output = observeOutput(write);
    const owner = residentExports(module, output.write);
    if (typeof owner.sods_prepare_direct_v1 !== 'function')
      throw new TypeError('incompatible Sods direct entry compiler');
    feedSource(owner, parsed);
    if (owner.sods_prepare_direct_v1(parsed.bias, parsed.explicit) !== 1)
      throw new RangeError('unsupported program input');

    // ELF and seed are owned now. Read argv and env elements after yielding.
    await undefined;
    const profile = preparationProfile(owner.sods_program_contract?.());
    const learning = directLearning(owner, makeDirectory, profile);
    const process = attach(owner, {
      realtimeMilliseconds, privateCatalog: profile === 'S20JQ002', directSnapshot: true,
    }, learning);
    return runProcess(process, inputs, output, {kind: 'elf'});
  };
}

/** Translate once and reuse the image across independent launches. */
export function createImageCompiler(compiler: CompilerInput) {
  return openImageCompiler(compiler, 'standalone');
}

/** Keep the resident module and install the entry in each new owner's table. */
export function createFixedImageCompiler(compiler: CompilerInput) {
  return openImageCompiler(compiler, 'fixed');
}

/** Only an owned image can share preparation across launches. */
export async function runImage(
  input: CompilerInput | ProgramImage, write: OutputSink, options: RunOptions = {},
): Promise<number> {
  const {realtimeMilliseconds, inputs} = runOptions(write, options);
  const image = imageState(input);

  // A precompiled module needs the same yield before reading argv and env.
  // Do not await a caller-supplied object.
  let module: WebAssembly.Module;
  if (image?.fixed) {
    module = image.fixed.module;
    await undefined;
  } else if (image) {
    module = await image.module();
  } else if (input instanceof WebAssembly.Module) {
    module = input;
    await undefined;
  } else {
    module = await WebAssembly.compile(ownedBytes(input));
  }

  const output = observeOutput(write);
  const observeFirst = image !== undefined && !image.fixed && realtimeMilliseconds === undefined;
  const process = instantiate(
    module, output.write, {realtimeMilliseconds}, image?.learning,
    image && (() => recordCompilation(image.work)), image?.fixed?.boot,
    observeFirst,
  );
  return runProcess(process, inputs, output, image
    ? {kind: 'image', work: image.work, options}
    : {kind: 'wasm', options});
}

export {
  createElfRunner as openDirect,
  createImageCompiler as open,
  createFixedImageCompiler as openFixed,
  runImage as run,
};

function runOptions(write: OutputSink, options: RunOptions) {
  const {realtimeMilliseconds} = options;
  if (realtimeMilliseconds !== undefined && typeof realtimeMilliseconds !== 'function')
    throw new TypeError('realtimeMilliseconds must be a synchronous clock');
  if (typeof write !== 'function') throw new TypeError('an output transport is required');
  return {realtimeMilliseconds, inputs: captureInputs(options)};
}

async function openImageCompiler(compilerBytes: CompilerInput, format: 'standalone' | 'fixed'): Promise<ImageCompiler> {
  const fixed = format === 'fixed';
  const module = compilerBytes instanceof WebAssembly.Module ? compilerBytes : await compileResident(compilerBytes);
  const templates = WebAssembly.Module.customSections(module, 'sods.engine');
  if (templates.length !== 1) throw new TypeError('compiler needs exactly one sods.engine section');
  const bytes = new Uint8Array(templates[0]);
  const compiler = new WebAssembly.Instance(module, {io: {write() {
    throw new Error('translation cannot perform guest output');
  }}}).exports as EngineExports;
  if (fixed && typeof compiler.sods_entry_packet !== 'function')
    throw new TypeError('incompatible Sods fixed entry compiler');
  transfer(compiler, bytes);
  if (compiler.sods_compiler() !== 1) throw new TypeError('incompatible Sods compiler');
  const makeDirectory = directoryFactory(module);
  return function translate(elf: Uint8Array, options: SourceOptions = {}) {
    const parsed = sourceOptions(elf, options);
    const {bias, explicit} = parsed;
    feedSource(compiler, parsed);
    const prepare = fixed ? compiler.sods_prepare_input : compiler.sods_translate;
    if (prepare(bias, explicit) !== 1) throw new RangeError('unsupported program input');

    const wire = copyOutput(compiler);
    const admission = counters('translation', [
      'inputBytes', 'elfBytes', 'ownedElfCopiedBytes', 'filePayloadCopiedBytes', 'declaredBssBytes',
      'composedPageZeroedBytes', 'frameAllocatedZeroedBytes', 'frameClearedBytes', 'frameCopiedBytes',
      'initialStarts', 'initialFetchedBytes', 'initialDecoded', 'initialEmitted', 'initialGeneratedUnits', 'rootBytes',
    ], i => compiler.sods_admission_work(i));
    const source = counters('source', [
      'transferred', 'headers', 'ranges', 'mapped', 'zero', 'staged', 'reserved',
    ], i => compiler.sods_source_work(i));

    // The final passive segment owns the exact source and namespace bytes.
    const origin: ProgramOrigin = {
      contract: compiler.sods_program_contract?.(), templates: compiler.sods_template_contract?.(),
      explicit, bias, input: wire.subarray(wire.length - admission.inputBytes),
    };
    if (compiler.sods_entry_work) {
      const names = ['starts', 'fetched', 'decoded', 'emitted', 'edges', 'codeBytes', 'frontier'];
      origin.entry = Object.freeze(Object.fromEntries(
        names.map((name, i) => [name, compiler.sods_entry_work!(i) >>> 0]),
      )) as EntryWork;
    }
    origin.cmc = compiler.sods_cmc_contract?.();
    if (!fixed) return programImage(wire, admission, source, makeDirectory, origin);

    const entry = entryObject(compiler);
    return programImage({
      module,
      boot(owner) {
        transfer(owner, wire);
        if (owner.sods_program_load(bias, explicit) !== 1) throw new RangeError('unsupported program input');
        entry.link(owner);
      },
      wrap() {
        if (entry.wrap(compiler, wire, bias, explicit) !== 1) throw new RangeError('unsupported program input');
        return copyOutput(compiler);
      },
    }, admission, source, makeDirectory, origin);
  };
}

function copyOutput(compiler: EngineExports) {
  return new Uint8Array(compiler.memory.buffer, compiler.sods_output_pointer() >>> 0,
    compiler.sods_output_length() >>> 0).slice();
}

function counters<K extends string>(label: string, names: K[], read: (index: number) => bigint) {
  return Object.freeze(Object.fromEntries(names.map((name, i) => {
    const value = BigInt.asUintN(64, read(i));
    if (value > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error(label + ' measurement unavailable');
    return [name, Number(value)];
  }))) as Readonly<Record<K, number>>;
}

function sourceOptions(elf: Uint8Array, options: SourceOptions) {
  if (options.profile === 'userspace' && options.files !== undefined)
    throw new TypeError('the external process owner supplies its namespace');
  const bias = options.loadBias;
  if (bias !== undefined && (typeof bias !== 'bigint' || bias < 0n ||
      bias > 0xffff_ffff_ffff_ffffn || (bias & 4095n) !== 0n))
    throw new RangeError('load bias must be page-aligned u64');
  const source = ownedBytes(elf);
  const namespace = namespaceInput(options.files);
  const explicit: 0 | 1 = bias === undefined ? 0 : 1;
  return {source, namespace, bias: bias ?? 0n, explicit};
}

// Rust asks for each range. Copy only the requested bytes into the owner's memory.
function feedSource(ingress: EngineExports, {source, namespace, bias, explicit}: ReturnType<typeof sourceOptions>) {
  if (ingress.sods_source_begin(BigInt(source.length), bias, explicit) !== 1)
    throw new RangeError('unsupported program input');
  for (;;) {
    const length = ingress.sods_source_length() >>> 0;
    if (!length) break;
    const offset = Number(BigInt.asUintN(64, ingress.sods_source_offset()));
    const pointer = ingress.sods_source_pointer() >>> 0;
    if (!pointer || !Number.isSafeInteger(offset) || offset > source.length - length)
      throw new RangeError('invalid source request');
    new Uint8Array(ingress.memory.buffer, pointer, length)
      .set(new Uint8Array(source.buffer, source.byteOffset + offset, length));
    if (ingress.sods_source_commit() === 0) throw new RangeError('unsupported program input');
  }
  transfer(ingress, namespace);
}

// Fixed images keep one relocatable object and at most one compiled entry
// module. Each launch installs its functions in that owner's table; neither
// instruction dispatch nor a guest callback goes through this adapter.
function entryObject(e: EngineExports) {
  const length = e.sods_entry_packet!(1) >>> 0;
  if (length < 16) throw new Error('invalid initial entry packet');
  const packet = new Uint8Array(e.memory.buffer, e.sods_entry_packet!(0) >>> 0, length).slice();
  e.sods_entry_packet!(2);
  const view = new DataView(packet.buffer);
  const n = view.getUint32(0, true), end = 16 + view.getUint32(4, true);
  const at = end + 4 * view.getUint32(8, true) + view.getUint32(12, true);
  if (at > length || (n === 0) !== (at === length))
    throw new Error('invalid initial entry packet');
  let module: WebAssembly.Module | undefined;
  return {
    link(owner: EngineExports) {
      const table = owner.__indirect_function_table;
      const base = table.grow(n);
      if (n) {
        module ??= new WebAssembly.Module(packet.subarray(at));
        installEntry(owner, table, base, module);
      }
      transfer(owner, packet.subarray(16, end));
      if (owner.sods_entry_bind(base) !== 1) throw new Error('invalid initial entry binding');
    },
    wrap(compiler: EngineExports, wire: Bytes, bias: bigint, explicit: number) {
      // Do not charge generated code against the frame's input-size limit.
      transfer(compiler, packet.subarray(0, at));
      if (compiler.sods_stage_entry() !== 1) return 0;
      transfer(compiler, wire);
      return compiler.sods_wrap_entry(bias, explicit);
    }
  };
}

function installEntry(owner: EngineExports, table: WebAssembly.Table, base: number, module: WebAssembly.Module) {
  new WebAssembly.Instance(module, {entry: {
    memory: owner.memory, read: owner.sods_region_read, table, base
  }});
}

// Private recipe retention never consumes catalog updates or templates.
// Keep Rust negotiation at start, and allocate the JS maps on first use.
function directLearning(e: EngineExports, makeDirectory: DirectoryFactory, profile: PreparationProfile | undefined): PreparationCache | undefined {
  if (profile === undefined) return;
  if (profile !== 'S20JQ002' || typeof e.sods_retain_preparation !== 'function'
      || typeof e.sods_private_recipe_retention !== 'function')
    return learningCache(makeDirectory, profile);
  let cache: PreparationCache | undefined;
  const get = () => cache ??= learningCache(makeDirectory, profile);
  return {
    compile(...args) { return get().compile(...args); },
    module(id, cap) { return get().module(id, cap); },
    refused() { get().refused(); }
  };
}

// Invoke intrinsic accessors, not caller-defined buffer/subarray hooks. The
// ArrayBuffer accessor rejects SharedArrayBuffer even from another realm.
const typed: object=Object.getPrototypeOf(Uint8Array.prototype);
const bufferOf=Object.getOwnPropertyDescriptor(typed,'buffer')!.get! as (this: Uint8Array) => ArrayBuffer;
const offsetOf=Object.getOwnPropertyDescriptor(typed,'byteOffset')!.get! as (this: Uint8Array) => number;
const lengthOf=Object.getOwnPropertyDescriptor(typed,'byteLength')!.get! as (this: Uint8Array) => number;
const kindOf=Object.getOwnPropertyDescriptor(typed,Symbol.toStringTag)!.get! as (this: unknown) => string | undefined;
const bufferLength=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'byteLength')!.get! as (this: ArrayBuffer) => number;
const resizableOf=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'resizable')?.get;
// Instrumentation may already be installed when the SDK is imported. Only
// a known native representation may borrow the caller's BufferSource. Other
// engines/wrappers safely fall back to an owned copy (no integrity claim in
// a realm where the JavaScript intrinsics themselves have been replaced).
const compileAtLoad: unknown=Object.getOwnPropertyDescriptor(WebAssembly,'compile')?.value;
const nativeCompile=typeof compileAtLoad==='function' && Function.prototype.toString.call(compileAtLoad)==='function compile() { [native code] }'
  ? compileAtLoad : undefined;
const copyInto=Uint8Array.prototype.set;
const apply=Reflect.apply;
function ownedBytes(bytes: unknown): Bytes {
  if (kindOf.call(bytes)!=='Uint8Array') throw new TypeError('expected bytes');
  const buffer=bufferOf.call(bytes as Uint8Array),offset=offsetOf.call(bytes as Uint8Array),length=lengthOf.call(bytes as Uint8Array);
  bufferLength.call(buffer);
  // Construction validates attachment even when detachment reported length 0.
  const view=new Uint8Array(buffer,offset,length);
  if (!length) throw new TypeError('expected nonempty attached bytes');
  return view;
}
function transfer(exports: EngineExports, bytes: Uint8Array) {
  const pointer = exports.sods_input(bytes.length) >>> 0;
  if (!pointer) throw new RangeError('input capacity');
  new Uint8Array(exports.memory.buffer, pointer, bytes.length).set(bytes);
}

function compileResident(input: CompilerInput): WebAssembly.Module | Promise<WebAssembly.Module> {
  if (input instanceof WebAssembly.Module) return input;
  const compile=WebAssembly.compile;
  if (kindOf.call(input)!=='Uint8Array') throw new TypeError('expected bytes');
  const buffer=bufferOf.call(input);
  bufferLength.call(buffer); // rejects SharedArrayBuffer, even if empty
  const length=lengthOf.call(input);
  if (!length) {
    // Detached/OOB/empty have the same reported length, but the existing
    // validation deliberately distinguishes a detached backing store.
    ownedBytes(input);
  }
  if (!nativeCompile || compile!==nativeCompile || resizableOf?.call(buffer)) {
    // Non-native instrumentation may save the view and compile it later.
    // Keep the explicit fixed-size snapshot for it and for resizable buffers.
    const copy=new Uint8Array(length);
    copyInto.call(copy,input);
    return apply(compile,WebAssembly,[copy]);
  }
  // The native API snapshots this exact BufferSource before returning its
  // promise. Its intrinsic view range works for Buffer and foreign realms
  // without any caller getters or an intermediate Uint8Array.
  return compile(input as Bytes);
}
export interface LinuxBoot {
  image: Bytes;
  initrd?: Bytes;
  /** Merged EROFS metadata followed by its ordered, immutable data layers. */
  rootfs?: Bytes | readonly Bytes[];
  /** Optional work bound for reaching the rootfs request barrier. */
  bootUnits?: bigint;
  /** Batch uses fixed E820 reservations. Other images follow usable RAM. */
  memoryImage?: {bytes: Bytes; type: 'reserved' | 'pmem' | 'batch'};
  /** Fresh 32-byte bootloader entropy for Linux SETUP_RNG_SEED. */
  rngSeed?: Bytes;
  commandLine?: string;
  ramBytes?: number;
}

/** A rootfs runs to the single request barrier. Raw boots stop at the kernel entry. */
export async function startMachine(compiler: CompilerInput, options: LinuxBoot) {
  const {image, initrd, rootfs, memoryImage, rngSeed} = options;
  const batch = rootfs !== undefined || memoryImage?.type === 'batch';
  if (rootfs !== undefined && (initrd !== undefined || memoryImage !== undefined))
    throw new TypeError('rootfs already supplies the boot image');
  const ramBytes = options.ramBytes ?? (batch ? 32 : 512) * 1024 * 1024;
  // Fixed kernel and mmap placement lets every process of a batch reuse the
  // same compiled code for the same shared libraries.
  const commandLine = options.commandLine ?? (batch
    ? 'root=sods rootfstype=erofs_ram ro init=/init nokaslr norandmaps quiet lpj=3054546 random.trust_bootloader=on panic=-1'
    : '');
  if (!Number.isSafeInteger(ramBytes) || ramBytes < 2097152 ||
      ramBytes > 1073741824 || ramBytes % 4096) throw new RangeError('physical RAM size');
  if (typeof commandLine !== 'string' || commandLine.includes('\0')) throw new RangeError('invalid command line');
  const kernel = ownedBytes(image);
  const disk = initrd === undefined ? new Uint8Array() : ownedBytes(initrd);
  const cmd = new TextEncoder().encode(commandLine);
  const parts = rootfs === undefined ? (memoryImage ? [ownedBytes(memoryImage.bytes)] : [])
    : (Array.isArray(rootfs) ? rootfs : [rootfs]).map(ownedBytes);
  const type = rootfs === undefined ? memoryImage?.type : 'batch';
  const kind = type === 'reserved' ? 2 : type === 'pmem' ? 12 : type === 'batch' ? 3 : 0;
  const extraSize = parts.reduce((n, part) => n + part.length, 0);
  if ((extraSize && !kind) || parts.some(part => part.length % 4096) || (batch && !extraSize)
      || ramBytes + extraSize > 1073741824) throw new RangeError('invalid physical image');
  const seed = rngSeed === undefined ? (batch ? globalThis.crypto.getRandomValues(new Uint8Array(32))
    : new Uint8Array()) : ownedBytes(rngSeed);
  if (seed.length && seed.length !== 32) throw new RangeError('Linux boot seed size');
  const length = kernel.length + disk.length + extraSize + seed.length + cmd.length;
  if (length > 128 * 1024 * 1024) throw new RangeError('boot input capacity');
  // Capture bytes before the first asynchronous boundary.
  const bytes = new Uint8Array(length);
  let at = 0;
  for (const part of [kernel, disk, ...parts, seed, cmd]) {
    bytes.set(part, at);
    at += part.length;
  }
  const kernelSize = kernel.length, diskSize = disk.length, seedSize = seed.length;
  const module = await compileResident(compiler);
  const e = residentExports(module, () => { throw new Error('unexpected process write from guest CPU'); });
  if (!e.sods_linux || !e.sods_mode || !e.sods_physical || !e.sods_instruction_byte ||
      !e.sods_transmit || !e.sods_receive) throw new TypeError('machine ABI unavailable');
  if ((extraSize || seedSize) && !e.sods_linux_boot) throw new TypeError('extended boot ABI unavailable');
  transfer(e, bytes);
  const loaded = e.sods_linux_boot
    ? e.sods_linux_boot(kernelSize, diskSize, ramBytes, extraSize, kind, seedSize)
    : e.sods_linux(kernelSize, diskSize, ramBytes);
  if (loaded !== 1) throw new RangeError('invalid Linux boot layout');
  if (batch && (!e.sods_batch || !e.sods_batch_ready || !e.sods_batch_output || !e.sods_abandon_batch))
    throw new TypeError('batch ABI unavailable');
  const cpu = attach(e, {});
  function submitBatch(argv: readonly string[], input: Uint8Array = new Uint8Array()) {
    if (type !== 'batch' || !e.sods_batch) throw new TypeError('batch boot required');
    if (!argv.length || !argv[0] || argv.length > 256 || argv.some(a => typeof a !== 'string' || a.includes('\0')))
      throw new RangeError('invalid argv');
    if (kindOf.call(input) !== 'Uint8Array') throw new TypeError('expected bytes');
    const args = new TextEncoder().encode(argv.join('\0') + '\0');
    if (args.length > 3840 || input.length > 4096) throw new RangeError('batch capacity');
    const request = new Uint8Array(32 + args.length + input.length);
    globalThis.crypto.getRandomValues(request.subarray(0, 32));
    request.set(args, 32);
    request.set(input, 32 + args.length);
    transfer(e, request);
    const pages = e.sods_batch(args.length);
    if (pages < 0) throw new Error('not at a batch boundary');
    return pages;
  }
  async function untilHalt(limit?: bigint) {
    const end = limit === undefined ? undefined : cpu.work().units + limit;
    for (;;) {
      const remaining = end === undefined ? 2_000_000n : end - cpu.work().units;
      if (remaining <= 0n) throw new RangeError('batch work limit');
      const stop = cpu.run(remaining >= 2_000_000n ? 2_000_000 : Number(remaining));
      if (stop.code === STOP.halt) return;
      if (stop.code === STOP.compile) await cpu.compilePending();
      else if (stop.code !== STOP.budget) throw new Error(`Linux stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
  }
  let executing = false;
  /** Replay the prepared Linux image with fresh inputs and entropy. The optional
   * work limit covers this request, including repeated instruction elements. */
  async function runBatch(argv: readonly string[], input: Uint8Array = new Uint8Array(), maxUnits?: bigint) {
    if (!batch || !e.sods_batch_output) throw new TypeError('batch boot required');
    if (executing) throw new Error('a batch is already running');
    if (maxUnits !== undefined && (typeof maxUnits !== 'bigint' || maxUnits <= 0n))
      throw new RangeError('batch work limit');
    executing = true;
    let submitted = false;
    try {
      const restoredPages = submitBatch(argv, input);
      submitted = true;
      await untilHalt(maxUnits);
      const p = e.sods_batch_output() >>> 0;
      if (!p) throw new Error('invalid or truncated batch result');
      const view = new DataView(e.memory.buffer, p, 5);
      const n = view.getUint16(1, true), m = view.getUint16(3, true);
      if (n > 4096 || m > 4096) throw new RangeError('batch result length');
      const data = new Uint8Array(e.memory.buffer, p + 5, n + m);
      return {exit: view.getUint8(0), stdout: data.slice(0,n), stderr: data.slice(n), restoredPages};
    } catch (err) {
      if (submitted) e.sods_abandon_batch!();
      throw err;
    } finally { executing = false; }
  }
  // The rootfs API pays for Linux startup only once. The low-level boot
  // contract remains unfunded, including explicit E820 images.
  if (rootfs !== undefined) {
    await untilHalt(options.bootUnits);
    if (!e.sods_batch_ready!()) throw new Error('Linux halted before the batch barrier');
  }
  return Object.freeze({
    context: cpu.context, work: cpu.work, run: cpu.run, compilePending: cpu.compilePending,
    discard: cpu.discard, mode: e.sods_mode, linkResolutions: cpu.linkResolutions,
    submitBatch, runBatch, resources: cpu.resources,
    /** Drain one byte from COM1. An empty queue has no byte. */
    transmit() {
      const byte = e.sods_transmit!();
      return byte < 0 ? undefined : byte;
    },
    /** A full receive buffer refuses the byte without overwriting guest data. */
    receive(byte: number) {
      if (!Number.isInteger(byte) || byte < 0 || byte > 255) throw new RangeError('serial byte');
      return e.sods_receive!(byte) === 1;
    },
    /** Up to 15 executable bytes at the current PC, without a guest fetch. */
    instructionBytes() {
      const bytes: number[] = [];
      for (let i = 0; i < 15; i++) {
        const value = e.sods_instruction_byte!(i);
        if (value < 0) break;
        bytes.push(value);
      }
      return Uint8Array.from(bytes);
    },
    physical8(address: bigint) {
      if (typeof address !== 'bigint' || address < 0n || (address >= BigInt(type === 'batch' ? ramBytes : ramBytes + extraSize)
          && !(type === 'batch' && ((address >= 0x40000000n && address < 0x40000000n + BigInt(extraSize))
            || (address >= 0x80000000n && address < 0x80004000n)))))
        throw new RangeError('physical address');
      const value = e.sods_physical!(address);
      if (value < 0) throw new RangeError('physical RAM unavailable');
      return value;
    },
  });
}
