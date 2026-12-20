import type {EngineExports, ProgramExports} from './abi.ts';
import type {Bytes, ProcessInput} from './contracts.ts';
import type {DirectoryFactory, PreparationCache} from './learning.ts';
import type {WorkTotals} from './work.ts';
import type {UserImage, UserStop} from '../../userspace.d.mts';
import {workTotals, recordWork, recordCompilation} from './work.ts';
import {attach, instantiate, STOP} from './engine.ts';
import {captureInputs} from './input.ts';
import {learningCache, preparationProfile} from './learning.ts';

export type Admission = Readonly<Record<'inputBytes' | 'elfBytes' | 'ownedElfCopiedBytes' |
  'filePayloadCopiedBytes' | 'declaredBssBytes' | 'composedPageZeroedBytes' | 'frameAllocatedZeroedBytes' |
  'frameClearedBytes' | 'frameCopiedBytes' | 'initialStarts' | 'initialFetchedBytes' | 'initialDecoded' |
  'initialEmitted' | 'initialGeneratedUnits' | 'rootBytes', number>>;
export type SourceWork = Readonly<Record<'transferred' | 'headers' | 'ranges' | 'mapped' | 'zero' | 'staged' | 'reserved', number>>;
export type EntryWork = Readonly<Record<'starts' | 'fetched' | 'decoded' | 'emitted' | 'edges' | 'codeBytes' | 'frontier', number>>;
export interface ProgramOrigin {
  input: Bytes; explicit: 0 | 1; bias: bigint;
  contract?: number; templates?: number; cmc?: number; entry?: EntryWork;
}
export interface FixedProgram {
  module: WebAssembly.Module;
  boot(owner: EngineExports): void;
  wrap(): Bytes;
}
interface ImageState {
  module(): Promise<WebAssembly.Module>;
  work: WorkTotals;
  learning: PreparationCache | undefined;
  fixed: FixedProgram | undefined;
}
export interface ProgramImage {
  readonly bytes: Bytes;
  readonly work: Readonly<WorkTotals>;
  readonly admission: Admission;
  readonly source: SourceWork;
  readonly entry: EntryWork | undefined;
  module(): Promise<WebAssembly.Module>;
  connect(exports: WebAssembly.Exports): () => Promise<number>;
}

// Each launch API recognizes only handles it issued for that kind of process.
const images = new WeakMap<object, ImageState>();
const externalImages = new WeakMap<UserImage, ImageState>();

export function imageState(image: unknown): ImageState | undefined {
  if (image !== null && typeof image === 'object') return images.get(image);
}

/** Owned program bytes and a shared root-module compilation. */
export function programImage(
  program: Bytes | FixedProgram, admission: Admission, source: SourceWork,
  makeDirectory: DirectoryFactory, origin: ProgramOrigin,
): ProgramImage {
  const fixed = program instanceof Uint8Array ? undefined : program;
  let wire: Bytes | undefined;
  let compiled: Promise<WebAssembly.Module> | undefined;
  // Fixed launches need a standalone root only for bytes, module or external use.
  function raw() {
    return wire ??= program instanceof Uint8Array ? program : program.wrap();
  }
  function module() {
    return compiled ??= WebAssembly.compile(raw());
  }
  const work = workTotals();
  const connected = new WeakSet<WebAssembly.Memory>();
  const profile = preparationProfile(origin.contract);
  const learning = profile === undefined ? undefined : learningCache(makeDirectory, profile, origin.templates);
  const image = Object.freeze({
    get bytes() { return raw().slice(); },
    work, admission, source, entry: origin.entry, module, connect,
  });
  images.set(image, {module, work, learning, fixed});
  return image;

  function connect(rawExports: WebAssembly.Exports) {
    const exports = rawExports as ProgramExports;
    if (!exports || !(exports.memory instanceof WebAssembly.Memory)
        || typeof exports.resume !== 'function' || typeof exports.address !== 'function')
      throw new TypeError('expected this Image root exports');
    if (connected.has(exports.memory)) throw new Error('process is already connected');
    requireSameProgram(exports, origin);

    const engine = attach(exports, {}, learning, () => recordCompilation(work));
    const record = recordWork(work, engine);
    const owner = exports.sods_owner();
    const table = exports.__indirect_function_table;
    let state: 'ready' | 'resuming' | 'servicing' | 'closed' = 'ready';
    const addresses = new WebAssembly.Instance(addressBridge(), {owner: {address: exports.address}});
    const callbacks = new WebAssembly.Instance(serviceBridge(), {owner: {service}});
    const first = table.grow(2);
    table.set(first, addresses.exports.address as Function);
    table.set(first + 1, callbacks.exports.service as Function);
    if (exports.sods_program_connect(first, first + 1) !== 1) {
      release();
      throw new Error('process is already executing or connected');
    }
    connected.add(exports.memory);
    engine.restoreLearning();
    exports.sods_root_release();
    return resume;

    async function resume() {
      if (state !== 'ready') throw new Error('process cannot resume');
      if (exports.sods_loop_request() === 0n) throw new Error('no prepared cold entry');
      state = 'resuming';
      try {
        if (!await engine.compilePending()) throw new Error('cold entry is no longer current');
        return exports.resume();
      } catch (error) {
        // Discard while the terminal hook is still installed.
        try { discard(); } catch { /* preserve the original error */ }
        throw error;
      } finally {
        if (state === 'resuming') state = 'ready';
      }
    }

    function service(current: bigint, ticket: bigint, pc: bigint, phase: number, left: number) {
      if (state === 'closed' || state === 'servicing' || current !== owner
          || exports.sods_program_check(current, ticket, pc, phase, left) !== 1)
        throw new Error('raw process callback is not current');
      // Rust can call back during resume. A terminal callback closes both.
      const before = state;
      state = 'servicing';
      try {
        switch (phase) {
          case 1:
            if (!engine.serviceCatalog()) throw new Error('missing catalog request');
            break;
          case 2:
            engine.collect();
            record();
            break;
          case 3:
            finish();
            break;
          default:
            throw new Error('unknown raw process phase');
        }
        return 1;
      } catch (error) {
        finish();
        throw error;
      } finally {
        if (state === 'servicing') state = before;
      }
    }

    function discard() {
      if (state === 'closed') return;
      try { exports.sods_discard(); } finally { finish(); }
    }

    function finish() {
      if (state === 'closed') return;
      state = 'closed';
      try {
        engine.collect();
        record();
      } finally {
        release();
      }
    }

    function release() {
      engine.releaseLearning();
      table.set(first, null);
      table.set(first + 1, null);
    }
  }
}

export function externalImage(program: ProgramImage): UserImage {
  const state = imageState(program);
  if (!state) throw new TypeError('expected an owned program image');
  const view = Object.freeze({
    profile: 'userspace' as const,
    get bytes() { return program.bytes; },
    work: state.work, module: state.module,
  });
  externalImages.set(view, state);
  return view;
}

export async function startExternalImage(view: UserImage, options: ProcessInput): Promise<UserStop> {
  const state = externalImages.get(view);
  if (!state) throw new TypeError('expected an owned userspace image');
  // Capture the seed before compilation yields. Read argv/env elements at start.
  const inputs = captureInputs(options);
  const engine = instantiate(await state.module(), () => {
    throw new Error('the external process owner must receive every syscall');
  }, {}, state.learning, ()=>recordCompilation(state.work));
  engine.start(inputs);
  engine.compileEntries();
  engine.externalCalls();
  const record = recordWork(state.work, engine);
  function next(): UserStop {
    for (;;) {
      const stop = engine.run(0xffff_ffff);
      if (stop.code === STOP.budget) continue;
      record();
      if (stop.code === STOP.syscall) return engine.syscall(next);
      if (stop.code === STOP.exit) {engine.releaseLearning();return Object.freeze({kind:'exit',status:stop.exit});}
      if (stop.code === STOP.compile) {
        let current = true;
        return Object.freeze({kind:'need-code',pc:stop.pc,async resume() {
          if (!current) throw new Error('compilation request already consumed');
          current = false;
          await engine.compilePending();
          return next();
        }});
      }
      throw new WebAssembly.RuntimeError(`guest execution stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
  }
  return next();
}


// A caller may instantiate raw bytes directly. No JavaScript object identity
// follows those bytes, so compare their exact original frame before creating
// a reader or table slot. A recognized contract is not a content fingerprint.
function requireSameProgram(e: ProgramExports,origin: ProgramOrigin){
  const refuse=(): never=>{throw new TypeError('root origin does not match this Image');};
  if(preparationProfile(origin.contract)===undefined || e.sods_program_contract?.()!==origin.contract ||
     (origin.cmc!==undefined && origin.cmc!==0x434d4301) || e.sods_cmc_contract?.()!==origin.cmc ||
     e.sods_root_explicit?.value!==origin.explicit ||
     e.sods_root_bias?.value!==BigInt.asIntN(64,origin.bias) ||
     e.sods_root_size?.value!==origin.input.length || typeof e.sods_root_read!=='function' ||
     typeof e.sods_root_release!=='function')refuse();
  for(let at=0;at<origin.input.length;at+=4096){
    const out=e.sods_root_read!(at)>>>0;
    if(!out)refuse();
    const n=Math.min(4096,origin.input.length-at), got=new Uint8Array(e.memory.buffer,out,n);
    for(let i=0;i<n;i++)if(got[i]!==origin.input[at+i])refuse();
  }
}

let addressModule: WebAssembly.Module | undefined;
function addressBridge(){
  return addressModule??=new WebAssembly.Module(new Uint8Array([
    0,97,115,109,1,0,0,0,
    1,8,1,96,3,126,126,127,1,127,
    2,17,1,5,111,119,110,101,114,7,97,100,100,114,101,115,115,0,0,
    7,11,1,7,97,100,100,114,101,115,115,0,0
  ]));
}

let serviceModule: WebAssembly.Module | undefined;
function serviceBridge(){
  return serviceModule??=new WebAssembly.Module(new Uint8Array([
    0,97,115,109,1,0,0,0,
    1,10,1,96,5,126,126,126,127,127,1,127,
    2,17,1,5,111,119,110,101,114,7,115,101,114,118,105,99,101,0,0,
    7,11,1,7,115,101,114,118,105,99,101,0,0
  ]));
}
