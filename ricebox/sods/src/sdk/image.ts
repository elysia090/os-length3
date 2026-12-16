import type {EngineExports, ProgramExports} from './abi.ts';
import type {Bytes, ProcessInput} from './contracts.ts';
import type {DirectoryFactory, PreparationCache} from './learning.ts';
import type {WorkTotals} from './work.ts';
import type {UserImage, UserStop} from '../../userspace.d.mts';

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

/** Owned immutable program bytes and a shared root-module compilation. */
import {workTotals,recordWork,recordCompilation} from './work.ts';
import {attach,instantiate} from './engine.ts';
import {captureInputs} from './input.ts';
import {learningCache,preparationProfile} from './learning.ts';
const images=new WeakMap<object, ImageState | ExternalProgram>();
// Parallel builds may share only while both implement this exact contract.
export function programImage(wire: Bytes | undefined,admission: Admission,source: SourceWork,makeDirectory: DirectoryFactory,origin: ProgramOrigin,fixed?: FixedProgram): ProgramImage {
  let compiled: Promise<WebAssembly.Module> | undefined;
  const raw = () => wire??=fixed!.wrap();
  const work=workTotals(), connected=new WeakSet<WebAssembly.Memory>();
  const profile=preparationProfile(origin.contract);
  const learning=profile===undefined ? undefined : learningCache(makeDirectory,profile,origin.templates);
  const image=Object.freeze({get bytes(){return raw().slice();},work,admission,source,entry:origin.entry,
    module(){return compiled??=WebAssembly.compile(raw());},
    connect(rawExports: WebAssembly.Exports) {
      const exports = rawExports as ProgramExports;
      if(!exports || !(exports.memory instanceof WebAssembly.Memory) || typeof exports.resume!=='function' || typeof exports.address!=='function')
        throw new TypeError('expected this Image root exports');
      if(connected.has(exports.memory))throw new Error('process is already connected');
      requireSameProgram(exports,origin);
      const engine=attach(exports,{},learning,()=>recordCompilation(work)), record=recordWork(work,engine);
      const owner=exports.sods_owner(), table=exports.__indirect_function_table;
      let pending=false, ended=false, servicing=false;
      const slots: number[]=[];
      function finish(){
        if(ended)return;
        ended=true;
        try{engine.collect();record();}finally{
          engine.releaseLearning();for(const slot of slots)table.set(slot,null);
        }
      }
      const addresses=new WebAssembly.Instance(addressBridge(),{owner:{address:exports.address}});
      const service=new WebAssembly.Instance(serviceBridge(),{owner:{service(current: bigint,ticket: bigint,pc: bigint,phase: number,left: number){
        if(ended||servicing||current!==owner||exports.sods_program_check(current,ticket,pc,phase,left)!==1)
          throw new Error('raw process callback is not current');
        servicing=true;
        try{
          if(phase===1){if(!engine.serviceCatalog())throw new Error('missing catalog request');}
          else if(phase===2){engine.collect();record();}
          else if(phase===3)finish();
          else throw new Error('unknown raw process phase');
          return 1;
        }catch(error){finish();throw error;}finally{servicing=false;}
      }}});
      for(const fn of [addresses.exports.address,service.exports.service]){
        const slot=table.grow(1);table.set(slot,fn as Function);slots.push(slot);
      }
      if(exports.sods_program_connect(...(slots as [number, number]))!==1){
        engine.releaseLearning();for(const slot of slots)table.set(slot,null);
        throw new Error('process is already executing or connected');
      }
      connected.add(exports.memory);engine.restoreLearning();exports.sods_root_release();
      return async function resume() {
        if(pending||ended||servicing)throw new Error('process cannot resume');
        if(exports.sods_loop_request()===0n)throw new Error('no prepared cold entry');
        pending=true;
        try {
          if(!await engine.compilePending())throw new Error('cold entry is no longer current');
          return exports.resume();
        } catch(error) {
          // Rust retirement calls the still-installed terminal hook. Clearing
          // that slot first traps and loses both the request and its cause.
          try {
            try { if(!ended)exports.sods_discard(); }
            finally { finish(); }
          } catch { /* preserve the original preparation or execution error */ }
          throw error;
        } finally {pending=false;}
      };
    }});
  images.set(image,{work,learning,fixed});return image;
}
// Both handles belong to one registry. Only the translation handle is legal for
// ordinary run/connect; the external handle starts a process with a caller-owned namespace.
const externalProgram=Symbol('external process');
interface ExternalProgram { [externalProgram]: ProgramImage }
export function imageState(image: unknown): ImageState | undefined {
  const record=images.get(image as object);
  return record && !Object.hasOwn(record, externalProgram) ? record as ImageState : undefined;
}
export function externalImage(program: ProgramImage): UserImage {
  if (!imageState(program)) throw new TypeError('expected an owned program image');
  const view=Object.freeze({profile:'userspace',get bytes() { return program.bytes; },
    work:program.work,module() { return program.module(); }});
  images.set(view,{[externalProgram]:program});
  return view;
}
export async function startExternalImage(view: UserImage, options: ProcessInput): Promise<UserStop> {
  const image=(images.get(view) as ExternalProgram | undefined)?.[externalProgram];
  if (!image) throw new TypeError('expected an owned userspace image');
  // Copy a supplied seed now. Its caller may reuse the buffer while the real
  // program is compiling. The existing launch code still validates argv/env.
  const inputs = captureInputs(options);
  const state=imageState(image)!;
  const engine = instantiate(await image.module(), () => {
    throw new Error('the external process owner must receive every syscall');
  }, {}, state.learning, ()=>recordCompilation(image.work));
  engine.start(inputs);
  engine.compileEntries();
  engine.externalCalls();
  const record = recordWork(image.work,engine);
  function next(): UserStop {
    for (;;) {
      const stop = engine.run(8192);
      if (stop.code === 0) continue;
      record();
      if (stop.code === 10) return engine.syscall(next);
      if (stop.code === 1) {engine.releaseLearning();return Object.freeze({kind:'exit',status:stop.exit});}
      if (stop.code === 6) {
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
