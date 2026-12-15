/** Owned ELF images and fresh processes, backed by one resident Rust CPU. */
import {attach,instantiate,residentExports,ownedDrive} from './engine.mjs';
import {recordWork,recordCompilation} from './work.mjs';
import {programImage,imageState} from './image.mjs';
import {learningCache,preparationProfile} from './learning.mjs';
import {captureInputs,namespaceInput} from './input.mjs';

// Invoke intrinsic accessors, not caller-defined buffer/subarray hooks. The
// ArrayBuffer accessor rejects SharedArrayBuffer even from another realm.
const typed=Object.getPrototypeOf(Uint8Array.prototype);
const bufferOf=Object.getOwnPropertyDescriptor(typed,'buffer').get;
const offsetOf=Object.getOwnPropertyDescriptor(typed,'byteOffset').get;
const lengthOf=Object.getOwnPropertyDescriptor(typed,'byteLength').get;
const kindOf=Object.getOwnPropertyDescriptor(typed,Symbol.toStringTag).get;
const bufferLength=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'byteLength').get;
const resizableOf=Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'resizable')?.get;
// Instrumentation may already be installed when the SDK is imported. Only
// a known native representation may borrow the caller's BufferSource. Other
// engines/wrappers safely fall back to an owned copy (no integrity claim in
// a realm where the JavaScript intrinsics themselves have been replaced).
const compileAtLoad=Object.getOwnPropertyDescriptor(WebAssembly,'compile')?.value;
const nativeCompile=typeof compileAtLoad==='function' && Function.prototype.toString.call(compileAtLoad)==='function compile() { [native code] }'
  ? compileAtLoad : undefined;
const copyInto=Uint8Array.prototype.set;
const apply=Reflect.apply;
function ownedBytes(bytes) {
  if (kindOf.call(bytes)!=='Uint8Array') throw new TypeError('expected bytes');
  const buffer=bufferOf.call(bytes),offset=offsetOf.call(bytes),length=lengthOf.call(bytes);
  bufferLength.call(buffer);
  // Construction validates attachment even when detachment reported length 0.
  const view=new Uint8Array(buffer,offset,length);
  if (!length) throw new TypeError('expected nonempty attached bytes');
  return view;
}
function transfer(exports, bytes) {
  const pointer = exports.sods_input(bytes.length) >>> 0;
  if (!pointer) throw new RangeError('input capacity');
  new Uint8Array(exports.memory.buffer, pointer, bytes.length).set(bytes);
}

function compileResident(input) {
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
  return compile(input);
}
const directoryModules=new WeakMap();
function directoryFactory(module){
  // A reader disappears with its owner. The only Image-wide mutable Rust
  // instance is an import-free metadata map, not a spare guest CPU or RAM.
  let directoryModule;
  function makeDirectory(){
    if(!directoryModule){
      directoryModule=directoryModules.get(module);
      if(!directoryModule){
        const sections=WebAssembly.Module.customSections(module,'sods.directory');
        if(sections.length!==1)throw Error('compiler needs one directory index');
        directoryModule=new WebAssembly.Module(sections[0]);
        directoryModules.set(module,directoryModule);
      }
    }
    return new WebAssembly.Instance(directoryModule).exports;
  }
  return makeDirectory;
}
function sourceOptions(elf, options){
  if (options.profile === 'userspace' && options.files !== undefined)
    throw new TypeError('the external process owner supplies its namespace');
  if (options.loadBias !== undefined && (typeof options.loadBias !== 'bigint' || options.loadBias < 0n || options.loadBias > 0xffffffffffffffffn || (options.loadBias & 4095n) !== 0n))
    throw new RangeError('load bias must be page-aligned u64');
  const source=ownedBytes(elf),namespace=namespaceInput(options.files);
  return {source,namespace,bias:options.loadBias??0n,explicit:options.loadBias===undefined?0:1};
}
function feedSource(ingress,{source,namespace,bias,explicit}){
  if (ingress.sods_source_begin(BigInt(source.length),bias,explicit)!==1)
    throw new RangeError('unsupported program input');
  for (;;) {
    const length=ingress.sods_source_length()>>>0;
    if (!length) break;
    const offset=Number(BigInt.asUintN(64,ingress.sods_source_offset()));
    const pointer=ingress.sods_source_pointer()>>>0;
    if (!pointer || !Number.isSafeInteger(offset) || offset>source.length-length)
      throw new RangeError('invalid source request');
    new Uint8Array(ingress.memory.buffer,pointer,length)
      .set(new Uint8Array(source.buffer,source.byteOffset+offset,length));
    if (ingress.sods_source_commit()===0) throw new RangeError('unsupported program input');
  }
  transfer(ingress,namespace);
}

// Fixed images keep one relocatable object and at most one compiled entry
// module. Each launch installs its functions in that owner's table; neither
// instruction dispatch nor a guest callback goes through this adapter.
function entryObject(e) {
  if (!e.sods_entry_packet) return;
  const packet = new Uint8Array(e.memory.buffer, e.sods_entry_packet(0) >>> 0,
    e.sods_entry_packet(1) >>> 0).slice();
  e.sods_entry_packet(2);
  const view = new DataView(packet.buffer);
  const n = view.getUint32(0, true), end = 16 + view.getUint32(4, true);
  const at = end + 4 * view.getUint32(8, true) + view.getUint32(12, true);
  let module;
  return {
    link(owner) {
      const table = owner.__indirect_function_table;
      const base = table.grow(n);
      if (n) {
        module ??= new WebAssembly.Module(packet.subarray(at));
        new WebAssembly.Instance(module, {entry: {
          memory: owner.memory, read: owner.sods_region_read, table, base
        }});
      }
      transfer(owner, packet.subarray(16, end));
      if (owner.sods_entry_bind(base) !== 1) throw new Error('invalid initial entry binding');
    },
    wrap(compiler, wire, bias, explicit) {
      // Do not charge generated code against the frame's input-size limit.
      transfer(compiler, packet.subarray(0, at));
      if (compiler.sods_stage_entry() !== 1) return 0;
      transfer(compiler, wire);
      return compiler.sods_wrap_entry(bias, explicit);
    }
  };
}

/** Compile the resident engine once. Translation admits and owns the source. */
export function open(compilerBytes) { return openPath(compilerBytes, false); }
// Keep the compact source frame separate from the reusable resident module.
export function openFixed(compilerBytes) { return openPath(compilerBytes, true); }
async function openPath(compilerBytes, fixed) {
  const module = compilerBytes instanceof WebAssembly.Module ? compilerBytes : await compileResident(compilerBytes);
  const templates = WebAssembly.Module.customSections(module, 'sods.engine');
  if (templates.length !== 1) throw new TypeError('compiler needs exactly one sods.engine section');
  const bytes = new Uint8Array(templates[0]);
  const compiler = new WebAssembly.Instance(module, {io: {write() {
    throw new Error('translation cannot perform guest output');
  }}}).exports;
  transfer(compiler, bytes);
  if (compiler.sods_compiler() !== 1) throw new TypeError('incompatible Sods compiler');
  const makeDirectory = directoryFactory(module);
  return function translate(elf, options = {}) {
    const parsed = sourceOptions(elf, options);
    const {bias,explicit}=parsed;
    feedSource(compiler,parsed);
    const prepare = fixed ? compiler.sods_prepare_input : compiler.sods_translate;
    if (prepare(bias, explicit)!==1) throw new RangeError('unsupported program input');
    const output = () => new Uint8Array(compiler.memory.buffer, compiler.sods_output_pointer() >>> 0,
      compiler.sods_output_length() >>> 0).slice();
    const wire = output();
    const names=['inputBytes','elfBytes','ownedElfCopiedBytes','filePayloadCopiedBytes','declaredBssBytes','composedPageZeroedBytes','frameAllocatedZeroedBytes','frameClearedBytes','frameCopiedBytes','initialStarts','initialFetchedBytes','initialDecoded','initialEmitted','initialGeneratedUnits','rootBytes'];
    const admission=Object.freeze(Object.fromEntries(names.map((name,index)=>{
      const value=BigInt.asUintN(64,compiler.sods_admission_work(index));
      if(value>BigInt(Number.MAX_SAFE_INTEGER))throw new Error('translation measurement unavailable');
      return [name,Number(value)];
    })));
    const sourceWork=Object.freeze(Object.fromEntries(['transferred','headers','ranges','mapped','zero','staged','reserved'].map((name,i)=>{
      const value=BigInt.asUintN(64,compiler.sods_source_work(i));
      if(value>BigInt(Number.MAX_SAFE_INTEGER))throw new Error('source measurement unavailable');
      return [name,Number(value)];
    })));
    // The canonical source/namespace frame is the final passive segment.
    // Borrow it from the owned root; do not retain or re-read the caller's ELF.
    const origin={contract:compiler.sods_program_contract?.(),templates:compiler.sods_template_contract?.(),explicit,bias,
      input:wire.subarray(wire.length-admission.inputBytes)};
    if (compiler.sods_entry_work) {
      origin.entry = Object.freeze(Object.fromEntries(
        ['starts','fetched','decoded','emitted','edges','codeBytes','frontier'].map(
          (key,i) => [key,compiler.sods_entry_work(i) >>> 0])));
    }
    origin.cmc = compiler.sods_cmc_contract?.();
    if (!fixed) return programImage(wire,admission,sourceWork,makeDirectory,origin);
    const entry = entryObject(compiler);
    return programImage(undefined,admission,sourceWork,makeDirectory,origin,{
      module,
      boot(owner){
        transfer(owner,wire);
        if(owner.sods_program_load(bias,explicit)!==1)throw new RangeError('unsupported program input');
        entry?.link(owner);
      },
      wrap(){
        if (!entry) transfer(compiler,wire);
        const ok = entry ? entry.wrap(compiler, wire, bias, explicit) : compiler.sods_wrap_input(bias,explicit);
        if(ok!==1)throw new RangeError('unsupported program input');
        return output();
      }
    });
  };
}

/** Launch an ELF in a fresh resident instance without creating a reusable Image.
 * The private instance belongs to this launch. */
export async function openDirect(compilerBytes) {
  const module = await compileResident(compilerBytes);
  const makeDirectory = directoryFactory(module);
  return async function runElf(elf, write, options = {}) {
    const {realtimeMilliseconds,inputs}=runOptions(write,options);
    const parsed=sourceOptions(elf,options);
    const output=observeOutput(write);
    const e=residentExports(module,output.write);
    feedSource(e,parsed);
    if(e.sods_prepare_direct(parsed.bias,parsed.explicit)!==1)
      throw new RangeError('unsupported program input');
    // Capture source synchronously; keep the same launch yield before
    // consuming argv/env values and creating a fresh loop reader.
    await undefined;
    const profile=preparationProfile(e.sods_program_contract?.());
    const learning=profile===undefined?undefined:learningCache(makeDirectory,profile);
    const state={learning};
    entryObject(e)?.link(e);
    const process=attach(e,{realtimeMilliseconds,deferFreshCatalog:true,directSnapshot:true,outputPending:output.pending},learning);
    return runProcess(process,state,inputs,output);
  };
}

function runOptions(write, options){
  const {realtimeMilliseconds}=options;
  if(realtimeMilliseconds!==undefined && typeof realtimeMilliseconds!=='function')
    throw new TypeError('realtimeMilliseconds must be a synchronous clock');
  if(typeof write!=='function') throw new TypeError('an output transport is required');
  return {realtimeMilliseconds,inputs:captureInputs(options)};
}

/** A raw independent Wasm root, compiled root, or owned Image has one CPU path. */
export async function run(input, write, options = {}) {
  // Seed bytes are owned before yielding; argv/env values are read on entry.
  const {realtimeMilliseconds,inputs}=runOptions(write,options);
  const state = imageState(input);
  let module;
  if (state?.fixed) { module=state.fixed.module; await undefined; }
  else if (state) module = await input.module();
  else if (input instanceof WebAssembly.Module) {
    // A precompiled image owes no compilation, but the public launch still
    // yields before it reads the selected vectors. Do not await a caller object.
    module = input;
    await undefined;
  } else module = await WebAssembly.compile(ownedBytes(input));
  const observeFirst=Boolean(state && !state.fixed && realtimeMilliseconds===undefined);
  const output=observeOutput(write);
  const process = instantiate(module, output.write, {realtimeMilliseconds}, state?.learning,
    state && (()=>recordCompilation(state.work)),state?.fixed?.boot,observeFirst);
  return runProcess(process,state,inputs,output,options);
}

function observeOutput(write) {
  let wrote = false;
  return {
    write(fd,bytes) { wrote = true; return write(fd,bytes); },
    pending() { return wrote; },
    take() { const pending = wrote; wrote = false; return pending; }
  };
}

// The host gets a responsiveness target, not a prescribed guest-instruction
// quantum. An individual dispatch or synchronous host call can overrun it.
const hostTurnMilliseconds = 4;
const maxGrant = 0xffff_ffff;
function nextGrant(used, elapsed, headroom) {
  // With no measured work, offer the smallest grant. Grow no faster than what
  // the last real grant demonstrated, with bounded geometric exploration.
  const next = elapsed > 0 ? Math.floor(used * headroom / elapsed) : maxGrant;
  return Math.max(1, Math.min(maxGrant, used * 2, next));
}

async function runProcess(process,state,inputs,output,ordinaryOptions) {
  process.start(inputs);
  process.enableEntry();
  if (state) process.linkedEntries();
  const record = state?.work ? recordWork(state.work,process,true) : undefined;
  if (ordinaryOptions?.files !== undefined) throw new TypeError('use the declared input namespace interface');
  // A task turn, not a resolved Promise, admits owner messages. The channel
  // is local to this run and is closed on every ordinary completion or error.
  let channel, resume, remaining = process.startupGrant();
  let deadline = performance.now() + hostTurnMilliseconds;
  let sampled = 0, busyMs = 0;
  let previousUnits = process.executionUnits();
  const turn = () => new Promise(resolve => {
    if (!channel) {
      channel = new MessageChannel();
      channel.port1.onmessage = () => { const next = resume; resume = undefined; next(); };
    }
    resume = resolve;
    channel.port2.postMessage(null);
  });
  try {
    for (;;) {
      const started = performance.now();
      const stop = process[ownedDrive](remaining, previousUnits);
      busyMs += performance.now() - started;
      const wrote = output.take();
      const units = process.executionUnits(), consumed = units - previousUnits;
      if (consumed < 0n || consumed > BigInt(remaining))
        throw new Error("execution exceeded the supplied work budget");
      previousUnits = units;
      const actual = Number(consumed);
      sampled += actual;
      remaining -= actual;
      record?.();
      if (stop.code === 0 || stop.code === 6) {
        if (stop.code === 6) {
          await process.compilePending();
          record?.();
        }
        const headroom = deadline - performance.now();
        if (wrote || headroom <= 0 || (stop.code === 0 && remaining !== 0)) {
          // In particular, a write at the exact budget limit is still a
          // real output checkpoint, not an ordinary exhausted grant.
          const grant = nextGrant(sampled,busyMs,hostTurnMilliseconds);
          await turn();
          deadline = performance.now() + hostTurnMilliseconds;
          remaining = grant;
          sampled = 0;
          busyMs = 0;
        } else if (remaining === 0) {
          remaining = nextGrant(sampled,busyMs,headroom);
          sampled = 0;
          busyMs = 0;
        }
        // A Hot handoff with residual grant keeps it until a real host turn.
        continue;
      }
      if (stop.code === 1) return stop.exit;
      throw new WebAssembly.RuntimeError(`guest execution stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
  } finally {
    process.releaseLearning();
    channel?.port1.close();
    channel?.port2.close();
  }
}
