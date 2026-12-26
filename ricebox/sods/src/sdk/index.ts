import type {EngineExports} from './abi.ts';
import type {Bytes, CompilerInput, OutputSink, RunOptions, SourceOptions} from './contracts.ts';
import type {DirectoryFactory, PreparationCache, PreparationProfile} from './learning.ts';
import {attach, instantiate, residentExports} from './engine.ts';
import {recordCompilation} from './work.ts';
import {observeOutput, runProcess} from './launch.ts';
import {programImage, imageState, type EntryWork, type ProgramImage, type ProgramOrigin} from './image.ts';
import {directoryFactory, learningCache, preparationProfile, directRecipes} from './learning.ts';
import {compileResident, ownedBytes, transfer} from './bytes.ts';
import {captureInputs, namespaceInput} from './input.ts';

export type {CompilerInput, InputFile, OutputSink, RunOptions, SourceOptions} from './contracts.ts';
export type {ProgramImage} from './image.ts';
export {resumeMachine, startMachine, type LinuxBoot, type SavedMachine} from './machine.ts';
export {virtioChannels, virtioDisk, type Channel, type Device, type DeviceLine, type DeviceRequest, type DiskStore} from './devices.ts';
export {virtioFiles, type FileServer, type FileServerOptions} from './files.ts';
export {FileTree, TreeError, TreeNode} from './tree.ts';
export type {LiveOptions} from './live.ts';
export type ElfRunner = (elf: Uint8Array, write: OutputSink, options?: RunOptions) => Promise<number>;
export type ImageCompiler = (elf: Uint8Array, options?: SourceOptions) => ProgramImage;

/** Compile the engine once. Each call starts a fresh process from the supplied ELF. */
export async function createElfRunner(compilerBytes: CompilerInput): Promise<ElfRunner> {
  const module = await compileResident(compilerBytes);
  const makeDirectory = directoryFactory(module);
  // Remember only the last observed size. The ELF can change between
  // launches, so this never selects code or affects an admission limit.
  const sizes = new WeakMap<Uint8Array, {starts: number}>();
  const recipes = directRecipes(makeDirectory);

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

    // Keep the counter reachable until exit without retaining the ELF.
    const hint = sizes.get(elf) ?? {starts: 0};
    if (owner.sods_hint_starts) {
      sizes.set(elf, hint);
      if (hint.starts > 256) owner.sods_hint_starts(hint.starts);
    }

    // ELF and seed are owned now. Read argv and env elements after yielding.
    await undefined;
    const profile = preparationProfile(owner.sods_program_contract?.());
    const learning = directLearning(owner, makeDirectory, profile, recipes);
    const process = attach(owner, {
      realtimeMilliseconds, privateCatalog: profile === 'S20JQ002', directSnapshot: true,
    }, learning);
    const done = runProcess(process, inputs, output, {kind: 'elf'});
    if (!owner.sods_hint_starts) return done;
    return done.then(status => {
      hint.starts = Math.min(Number(owner.sods_work(27)), 0xffff_ffff); // uniqueStarts
      return status;
    });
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
      contract: compiler.sods_program_contract?.(),
      explicit, bias, input: wire.subarray(wire.length - admission.inputBytes),
    };
    if (compiler.sods_entry_work) {
      const names = ['starts', 'fetched', 'decoded', 'emitted', 'edges', 'codeBytes', 'frontier'];
      origin.entry = Object.freeze(Object.fromEntries(
        names.map((name, i) => [name, compiler.sods_entry_work!(i) >>> 0]),
      )) as EntryWork;
    }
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

// Private recipe retention never consumes catalog updates.
function directLearning(e: EngineExports, makeDirectory: DirectoryFactory, profile: PreparationProfile | undefined,
  recipes: () => PreparationCache): PreparationCache | undefined {
  if (profile === undefined) return;
  if (profile !== 'S20JQ002' || typeof e.sods_retain_preparation !== 'function'
      || typeof e.sods_private_recipe_retention !== 'function')
    return learningCache(makeDirectory, profile);
  return recipes();
}
