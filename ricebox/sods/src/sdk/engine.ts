import {memoryBridge,bindingNames,memoryBindings,type MemoryObserver} from './mapped-memory.ts';
import type {EngineExports, StopCode} from './abi.ts';
import type {Bytes, OutputSink, ProcessInput} from './contracts.ts';
import {CATALOG_TRANSFER,localModules,type PreparationCache} from './learning.ts';
import {linkedBody,readLinked,rememberLinked,linkedModule,packLinked,placeLinked,unpackLinked,rememberAlone,aloneBytes,carriedAlone,type LinkedBody} from './linked.ts';
import type {WorkSnapshot} from './work.ts';
import type {MappedContext, MappedSpace} from '../mapped.d.mts';
import type {UserMemory} from '../../userspace.d.mts';

export type {EngineExports} from './abi.ts';
export type Engine = ReturnType<typeof attach>;
export const defaultWorkGrant = 8192;
interface EngineOptions {
  realtimeMilliseconds?: () => number;
  privateCatalog?: boolean;
  directSnapshot?: boolean;
  saved?: SavedTable & {module: WebAssembly.Module; code?: Bytes};
}
/** The translated part of the function table, in the order of its module. */
export interface SavedTable { length: number; slots: readonly number[]; alone: readonly number[]; free: readonly number[] }
// The host handles these resident ABI stops. All other codes keep their diagnostics.
export const STOP = Object.freeze({
  budget: 0, exit: 1, compile: 6, syscall: 10, catalog: 11, cutRefused: 12, halt: 13, device: 15,
} as const);
const cutReasons = ['unknown', 'meaning', 'owner', 'generation', 'bytes', 'entry', 'trap', 'capacity', 'mode', 'prefix','overlap'] as const;
interface CPUPosition { pc: bigint; flags: bigint; fault: bigint; cutRefusal?: typeof cutReasons[number] }
export type RunResult = CPUPosition & (
  { code: 1; exit: number } | { code: Exclude<StopCode, 1>; exit: null }
);
type OwnedRunResult = { code: 0 } | { code: 6 } | { code: 1; exit: number }
  | (CPUPosition & { code: Exclude<StopCode, 0 | 1 | 6>; exit: null });

// Only the owned SDK drive supplies a work snapshot across Dispatch.
export const ownedDrive = Symbol('Sods owned drive');
/** One resident module per engine version; no first-hit compilation callback. */
export async function open(bytes: BufferSource) {
  return WebAssembly.compile(bytes);
}
function processInput(argv: NonNullable<ProcessInput["argv"]>, env: NonNullable<ProcessInput["env"]>, random: Uint8Array) {
  if (!Array.isArray(argv) || !Array.isArray(env) || !(random instanceof Uint8Array) || random.length !== 16)
    throw new TypeError("invalid process inputs");
  const encoder = new TextEncoder();
  const strings = [...argv, ...env].map(value => {
    if (typeof value === "string") return encoder.encode(value);
    if (value instanceof Uint8Array) return value.slice();
    throw new TypeError("argument must be text or Unix bytes");
  });
  const data = new Uint8Array(8 + strings.reduce((n, s) => n + 4 + s.length, 0) + 16);
  const view = new DataView(data.buffer);
  view.setUint32(0, argv.length, true);
  view.setUint32(4, env.length, true);
  let at = 8;
  for (const value of strings) {
    view.setUint32(at, value.length, true);
    at += 4;
    data.set(value, at);
    at += value.length;
  }
  data.set(random, at);
  return data;
}
// Whole-RAM views stay private, including their backing buffer and species.
const U8 = Uint8Array;
const u8Slice = Function.call.bind(U8.prototype.slice) as (view: Uint8Array, start?: number, end?: number) => Bytes;
const viewLength = Function.call.bind(Object.getOwnPropertyDescriptor(
  Object.getPrototypeOf(U8.prototype), 'length')!.get!) as (view: Uint8Array) => number;
const defineOwn = Object.defineProperty;
const residents = new WeakMap<EngineExports, {
  module: WebAssembly.Module;
  snapshot(fd: number, address: number, length: number): number;
}>();
// A module's custom sections are immutable. Owners still bind separate
// instances and slots, and old residents still use the ordinary read ABI.
const scopedReaders = new WeakMap<WebAssembly.Module, boolean>();
function hasScopedRead(module: WebAssembly.Module) {
  let scoped = scopedReaders.get(module);
  if (scoped === undefined) {
    scoped = WebAssembly.Module.customSections(module,'sods.scoped-read.v1').length === 1;
    scopedReaders.set(module, scoped);
  }
  return scoped;
}
// One typed I/O bridge per JavaScript realm; no guest state or semantics.
let clockModule: WebAssembly.Module | undefined;
function clockBridge() {
  if (!clockModule) clockModule = new WebAssembly.Module(new Uint8Array([
    0,97,115,109,1,0,0,0,
    // (i32) -> i64, (i32,i32,i32) -> i32
    1,13,2,96,1,127,1,126,96,3,127,127,127,1,127,
    // The second import is a distinct SDK snapshot sink, not raw io.write.
    2,30,2,4,104,111,115,116,5,99,108,111,99,107,0,0,
           4,104,111,115,116,8,115,110,97,112,115,104,111,116,0,1,
    7,20,2,5,99,108,111,99,107,0,0,
           8,115,110,97,112,115,104,111,116,0,1
  ]));
  return clockModule;
}
const counters = ["retired", "fetched", "decoded", "ruleHits", "placementHits", "promoted",
  "invalidated", "evictions", "compiledEntries", "compiledRetired", "units", "cfgAdmitted",
  "cfgSplits", "cfgSplitNodes", "cfgEdgeUpdates", "buildNodes", "buildEdges", "regionPlans",
  "emittedNodes", "handoffs", "regionBuilds", "regionBytes", "regionBindings", "dependencyChecks", "emittedInstructions", "regionRequests", "learningRejected", "uniqueStarts"] as const;
// sods_work in abi/mod.rs numbers the public snapshot first. Extra
// measurements have fixed ABI slots outside the public snapshot.
const workIndex = {
  ...Object.fromEntries(counters.map((name, index) => [name, index])) as Record<typeof counters[number], number>,
  entryMetrics: 28, preparedDecodes: 46, linkResolutions: 51, replayUnits: 52,
};

// The counter is u64, while the optional capacity hint takes a Wasm i32.
// Saturate rather than wrapping a large previous run to a small hint.
export function observedStarts(owner: EngineExports): number {
  const starts = BigInt.asUintN(64, owner.sods_work(workIndex.uniqueStarts));
  return Math.min(Number(starts), 0xffff_ffff);
}

export function residentExports(module: WebAssembly.Module, write: OutputSink): EngineExports {
  let memory: WebAssembly.Memory, lastBuffer: ArrayBuffer | undefined, view: Uint8Array | undefined;
  function snapshot(fd: number, address: number, length: number) {
    const stream = fd >>> 0, buffer = memory.buffer, start = address >>> 0, n = length >>> 0;
    if (buffer !== lastBuffer || !view) {
      const next = new U8(buffer); // length-tracking on a resizable Wasm buffer
      defineOwn(next, 'constructor', {value: undefined});
      lastBuffer = buffer;
      view = next;
    }
    let bytes: Bytes;
    // slice clamps and an out-of-range indexed read gives undefined. Preserve
    // the old view constructor's bounds checks, even for a zero-length offer.
    if (start + n > viewLength(view)) bytes = u8Slice(new U8(buffer, start, n));
    else if (n === 1) { bytes = new U8(1); bytes[0] = view[start]; }
    else bytes = u8Slice(view, start, start + n);
    const value = write(stream, bytes);
    // Never ToPrimitive a caller-owned object, Symbol or bigint.
    if (typeof value === 'number' && (value | 0) === value && value <= n) return value;
    if (!Number.isInteger(value)) throw new TypeError("byte-write result must be an integer");
    throw new RangeError("byte-write result is outside the offered range");
  }
  const e = new WebAssembly.Instance(module, {io:{write:snapshot}}).exports as EngineExports;
  memory = e.memory;
  residents.set(e, {module,snapshot});
  return e;
}
// A custom clock can enter another reader synchronously during a grant.
const nativeClock=(() => {
  try {
    const date: unknown=Object.getOwnPropertyDescriptor(globalThis,'Date')?.value;
    const now: unknown=typeof date==='function' && Object.getOwnPropertyDescriptor(date,'now')?.value;
    if(typeof now==='function' && Function.prototype.toString.call(now)==='function now() { [native code] }')
      return now;
  } catch {
    // A host-supplied clock may not allow descriptor inspection.
  }
})();

// Packing policy. Amortize a new instance over at least 32 bodies and
// limit a single synchronous packing pass to 256. Below that cap, wait
// for a quiet interval after the last bind so bursts stay together.
// Replay work survives rollback. The interval counts guest work units.
const PACK_MINIMUM = 32, PACK_BATCH = 256;
const PACK_QUIET_UNITS = 1n << 22n;

export function instantiate(module: WebAssembly.Module, write: OutputSink, { realtimeMilliseconds = Date.now }: EngineOptions = {}, learning?: PreparationCache, onCompiled?: () => void, boot?: (owner: EngineExports) => void, observeFirst=false) {
  const e = residentExports(module, write);
  boot?.(e);
  return attach(e, {realtimeMilliseconds}, learning, onCompiled,
    observeFirst && nativeClock!==undefined && realtimeMilliseconds===nativeClock);
}
/** Attach transport to an already-created root without replacing its CPU/RAM. */
export function attach(e: EngineExports, {realtimeMilliseconds = Date.now, privateCatalog = false, directSnapshot = false, saved}: EngineOptions = {}, learning?: PreparationCache, onCompiled?: () => void, observeFirst=false) {
  const memory = e.memory;
  // A direct launch owns both its rules and its retained recipes. Only an
  // Image reader can receive observations from another process.
  const producerOnly=Boolean(privateCatalog && learning
    && typeof e.sods_retain_preparation==='function');
  const recipesOnly=producerOnly && typeof e.sods_private_recipe_retention==='function';
  const catalogOwner=producerOnly ? undefined : learning?.owner!();
  // A sole first reader can pause after its first reply. Once a peer
  // appears it stays active, even if that peer later leaves.
  let intake: 'first' | 'paused' | 'active' = 'active';
  let learningReleased = false;
  function releaseLearning() {
    if (learningReleased) return;
    learningReleased = true;
    catalogOwner?.release();
  }
  // Only the private direct-launch SDK opts into the typed borrowed write.
  const resident = residents.get(e);
  let local: ReturnType<typeof localModules> | undefined;
  const snapshot = directSnapshot ? resident?.snapshot : undefined;
  const copiedRun = snapshot && e.sods_run_snapshot;
  const clock = new WebAssembly.Instance(clockBridge(), { host: { snapshot: snapshot ?? (() => {
    throw new Error("raw output has no SDK snapshot receiver");
  }), clock(kind: number) {
    // CLOCK_MONOTONIC never follows a realtime source the host supplied.
    if (kind === 1) return BigInt(Math.floor(performance.now()));
    if (kind !== 0) throw new TypeError("unsupported clock source");
    const value = realtimeMilliseconds();
    if (!Number.isSafeInteger(value)) throw new TypeError("invalid realtime milliseconds");
    return BigInt(value);
  } } });
  const clockSlot = e.__indirect_function_table.grow(copiedRun ? 2 : 1);
  e.__indirect_function_table.set(clockSlot, clock.exports.clock as Function);
  const snapshotSlot = clockSlot + 1;
  if (copiedRun) e.__indirect_function_table.set(snapshotSlot, clock.exports.snapshot as Function);
  e.sods_clock(clockSlot);
  const ownedSlots = new Set<number>(), freeSlots: number[] = [];
  let compilations = 0;
  // Live linked regions by table slot. Each body moves from loose to
  // packed at most once, and a released slot can be reused in either set.
  const packed = new Map<number, LinkedBody>(), loose = new Map<number, LinkedBody>();
  // Regions that link to nothing keep their own module.
  const alone = new Map<number, Uint8Array<ArrayBuffer>>();
  // The slots of a saved machine's code that still hold it.
  const inherited = new Set<number>(saved?.slots);
  let boundAt = 0n;
  const regionImports = {memory, table: e.__indirect_function_table, target: e.sods_region_target!,
    read: e.sods_region_read, stack: e.sods_region_stack, effect: e.sods_region_effect!};
  function instantiate(module: WebAssembly.Module) {
    const scoped = e.sods_region_scoped_read && hasScopedRead(module);
    return new WebAssembly.Instance(module, {engine: {...regionImports, ...(scoped && {read: e.sods_region_scoped_read!})}}).exports;
  }
  if (saved) {
    // The memory this engine was given already names these slots.
    e.__indirect_function_table.grow(saved.length - e.__indirect_function_table.length);
    const place = (slot: number, region: Function) => { e.__indirect_function_table.set(slot, region); ownedSlots.add(slot); };
    placeLinked(saved.module, saved.slots.length, regionImports).forEach((region, i) => place(saved.slots[i]!, region));
    carriedAlone(saved.module).forEach((bytes, i) => {
      place(saved.alone[i]!, instantiate(new WebAssembly.Module(bytes)).run as Function);
      alone.set(saved.alone[i]!, bytes);
    });
    freeSlots.push(...saved.free);
  }
  function release(slot: number) {
    e.__indirect_function_table.set(slot, null);
    ownedSlots.delete(slot);
    packed.delete(slot);
    loose.delete(slot);
    inherited.delete(slot);
    alone.delete(slot);
    freeSlots.push(slot);
  }
  function drainReleased() {
    if (!ownedSlots.size) return;
    for (let slot; (slot = e.sods_released_slot() >>> 0) !== 0xffffffff; )
      if (ownedSlots.has(slot)) release(slot);
  }
  function input(bytes: Uint8Array) {
    const pointer = e.sods_input(bytes.length) >>> 0;
    if (!pointer) throw new RangeError("input capacity");
    new Uint8Array(memory.buffer, pointer, bytes.length).set(bytes);
  }
  function start({ argv = ["sods"], env = [], randomBytes }: ProcessInput = {}) {
    const random = randomBytes ?? crypto.getRandomValues(new Uint8Array(16));
    input(processInput(argv, env, random));
    if (e.sods_start() !== 1) throw new Error("invalid process inputs");
    e.sods_root_release?.();
    // Image owners consume the real entry section first. A sole reader can
    // pause subsequent self-imports only after that initial empty commit.
    const canPause = observeFirst && catalogOwner?.isSoleFirst()
      && e.sods_catalog_pause_empty && e.sods_catalog_resume_consuming && e.sods_retain_preparation;
    intake = canPause ? 'first' : 'active';
    restoreLearning(!producerOnly);
  }
  function restoreLearning(consume=true) {
    if(learning && (recipesOnly ? e.sods_private_recipe_retention!() : e.sods_learning_enable(consume?1:0))!==1)
      throw new Error("learning owner already executing");
    if(consume&&catalogOwner&&e.sods_catalog_scope(catalogOwner.imageTag,catalogOwner.readerTag)!==1)
      throw Error('catalog scope already set');

  }
  function compileEntries() {
    if (e.sods_compile_entries() !== 1) throw new Error("execution already started");
  }
  function exported(kind: number){
    const length=e.sods_learning_export(kind)>>>0;
    return new Uint8Array(memory.buffer,e.sods_input_pointer()>>>0,length).slice();
  }
  function collect(){if(learning&&!recipesOnly)for(;;){const length=e.sods_catalog_export()>>>0;if(!length)break;if(length>CATALOG_TRANSFER)throw Error('catalog export bound');const bytes=new Uint8Array(memory.buffer,e.sods_input_pointer()>>>0,length).slice();learning.rememberEntries!(bytes);}}
  function syncCatalog(){catalogOwner?.updates((bucket,slot)=>e.sods_catalog_invalidate(bucket,slot));}
  function serviceCatalog(){
    if(!catalogOwner)throw Error('no Image catalog');syncCatalog();
    const owner=e.sods_owner(),token=e.sods_catalog_request(0);if(token===0n)return false;
    const kind=Number(e.sods_catalog_request(1)),id=Number(e.sods_catalog_request(2)),offset=Number(e.sods_catalog_request(3));
    const reply=catalogOwner.request(kind,id,offset);if(reply.bytes.length>CATALOG_TRANSFER)throw Error('catalog transfer bound');
    let total=reply.total;
    if(kind===1){
     // Scoped transport header is private to this request, never retained in
     // the immutable shared cut. Write into guest input without another copy.
     const scope=[catalogOwner.imageTag,catalogOwner.readerTag,owner,token];
     const word=BigUint64Array.BYTES_PER_ELEMENT, header=scope.length*word;
     total+=header;
     if(total>CATALOG_TRANSFER)throw Error('catalog envelope bound');
     const p=e.sods_input(total)>>>0;if(!p)throw RangeError('catalog input capacity');
     const v=new DataView(memory.buffer,p,header);
     scope.forEach((x,i)=>v.setBigUint64(i*word,x,true));
     new Uint8Array(memory.buffer,p+header,reply.bytes.length).set(reply.bytes);
    } else input(reply.bytes);
    if(e.sods_catalog_commit(owner,token,total)!==1)throw Error('catalog request no longer belongs to this owner');
    // A copied envelope is not installed until the exact owner/ticket accepted it.
    reply.accepted?.();return true;
  }
  function submitPendingModule(receipt: Bytes | undefined) {
    // A directory stages its own copy before any suspension. A miss
    // submits the original view to the native compiler in this turn.
    const bytes=new Uint8Array(memory.buffer,e.sods_loop_pointer()>>>0,e.sods_loop_length()>>>0);
    // The guest stands still until it has this code, whatever its size, so
    // it compiles in the caller's turn: that skips the queue of the engine's
    // background compiler and leaves unused functions out.
    // Keep a promise boundary before callbacks and binding.
    const privateRegion = !learning;
    const produce = async (source: Bytes) => {
      // Copied before the wait: memory that grows meanwhile takes the view away.
      const body = readLinked(source), alone = !body && privateRegion ? source.slice() : undefined;
      const module = await new WebAssembly.Module(source);
      if (body) rememberLinked(module, body);
      else if (alone) rememberAlone(module, alone);
      compilations++;
      onCompiled?.();
      return module;
    };
    if (!receipt?.length) {
      const cache = privateRegion && resident ? (local ??= localModules(resident.module)) : undefined;
      const pending = cache ? cache(bytes, produce) : produce(bytes);
      return pending.then(module => ({module, id: 0}));
    }
    const entry=producerOnly ? undefined : Number(e.sods_catalog_entry());
    return learning!.compile(receipt,bytes,produce,entry);
  }
  interface PendingBinding {
    isCurrent(): boolean;
    bind(check?: () => void): boolean;
  }
  function preparePending(): PendingBinding | Promise<PendingBinding> | undefined {
    collect();
    const owner=e.sods_owner(), request=e.sods_loop_request();
    if(request===0n)return;
    const ready=({module:compiled,id:retained}: {module:WebAssembly.Module;id:number}): PendingBinding => {
      let unused=true;
      const sameRequest=()=>e.sods_owner()===owner && e.sods_loop_request()===request;
      return {
        isCurrent:()=>unused && sameRequest(),
        bind(check){
          if(!unused)throw new Error('compiled code reply already consumed');
          unused=false;
          if(!sameRequest())return false;
          check?.();
          if(retained && e.sods_retain_preparation?.(request,retained)!==1)learning!.refused();
          const region=instantiate(compiled);
          check?.();
          const slot=freeSlots.length?freeSlots.pop()!:e.__indirect_function_table.grow(1);
          // No slot is installed during native compilation. Only the exact
          // Rust reply can make this owner-private slot callable.
          e.__indirect_function_table.set(slot,region.run as Function);
          ownedSlots.add(slot);
          // An older artifact or owner starts at the normal entry cursor.
          const bind=e.sods_bind_cursor && region.resume===region.run?e.sods_bind_cursor:e.sods_bind;
          // A throwing bind retains the slot until engine retirement.
          if(bind(request,slot)===1){
            const body=linkedBody(compiled), own=aloneBytes(compiled);
            if(body){loose.set(slot,body);boundAt=e.sods_work(workIndex.replayUnits);}
            else if(own)alone.set(slot,own);
            drainReleased();return true;
          }
          release(slot);
          return false;
        },
      };
    };
    const artifact=e.sods_loop_artifact()>>>0;
    if(artifact){
      if(!learning)throw new Error('prepared artifact requires its Image owner');
      return ready({module:learning.module(artifact),id:0});
    }
    // Snapshot raw code synchronously in submitPendingModule. The promise
    // completion owns only the compiled result, never a borrowed Wasm view.
    const receipt=learning?exported(1):undefined;
    return submitPendingModule(receipt).then(ready);
  }
  // Group new bodies to improve instruction locality. Moving a hot body
  // into another module would restart host compilation at the baseline tier.
  // Leave earlier batches in their original table slots and native tier.
  function pack() {
    if (loose.size < PACK_MINIMUM) return;
    if (loose.size < PACK_BATCH && BigInt.asUintN(64, e.sods_work(workIndex.replayUnits) - boundAt) < PACK_QUIET_UNITS) return;
    const batch = [...loose].slice(0, PACK_BATCH);
    const functions = packLinked(batch.map(([, body]) => body), regionImports);
    batch.forEach(([slot, body], i) => {
      e.__indirect_function_table.set(slot, functions[i]!);
      packed.set(slot, body);
      loose.delete(slot);
    });
  }
  /** All live translated code, for an engine that starts from a copy of this memory. */
  function saveCode(): {table: SavedTable; code: Bytes} {
    if (e.sods_loop_request() !== 0n) throw new Error('a compilation is pending');
    drainReleased();
    if (inherited.size && !saved!.code) throw new TypeError('this machine was resumed from a compiled module, not from bytes');
    const bodies = inherited.size ? unpackLinked(saved!.code!) : [];
    const live = [...saved?.slots.flatMap((slot, i) => inherited.has(slot) ? [[slot, bodies[i]!] as const] : []) ?? [],
      ...packed, ...loose];
    if (live.length + alone.size !== ownedSlots.size) throw new Error('this engine holds code it cannot save');
    return {
      table: {length: e.__indirect_function_table.length, slots: live.map(([slot]) => slot), alone: [...alone.keys()], free: [...freeSlots]},
      code: linkedModule(live.map(([, body]) => body), [...alone.values()]),
    };
  }
  const advance = copiedRun ? (fuel: number) => copiedRun(fuel, 0, snapshotSlot) : e.sods_run;
  const cooperate = copiedRun ? (fuel: number) => copiedRun(fuel, 1, snapshotSlot) : e.sods_run_cooperative;

  function drive(budget: number, cooperative: boolean): RunResult;
  function drive(budget: number, cooperative: boolean, unitsAtEntry: bigint): OwnedRunResult;
  function drive(budget: number, cooperative: boolean, unitsAtEntry?: bigint): RunResult | OwnedRunResult {
    if (!Number.isSafeInteger(budget) || budget < 0 || budget > 0xffffffff) throw new RangeError("budget must be a u32 integer");
    const run = cooperative ? cooperate : advance;

    let code: StopCode;
    if (!budget || !catalogOwner || (intake === 'paused' && catalogOwner.isSoleFirst())) {
      code = run(budget);
    } else {
      syncCatalog();
      if (intake === 'paused') {
        if (e.sods_catalog_resume_consuming!(catalogOwner.imageTag, catalogOwner.readerTag) !== 1)
          throw Error('could not start shared catalog consumption');
        intake = 'active';
      }

      // Every synchronous catalog reply continues the original grant.
      const start = unitsAtEntry ?? e.sods_work(workIndex.units);
      code = run(budget);
      while (code === STOP.catalog) {
        const used = BigInt.asUintN(64, e.sods_work(workIndex.units) - start);
        if (used > BigInt(budget) || !serviceCatalog())
          throw Error('catalog service exceeded execution budget');
        if (intake === 'first') {
          const paused = catalogOwner.isSoleFirst()
            && e.sods_catalog_pause_empty!(catalogOwner.imageTag, catalogOwner.readerTag) === 1;
          intake = paused ? 'paused' : 'active';
        }
        code = run(budget - Number(used));
      }
    }
    collect();
    drainReleased();
    pack();
    // runProcess consumes only the stop reason on normal grants. Keep
    // full diagnostics for traps and the public engine.run interface.
    if (unitsAtEntry !== undefined) {
      if (code === STOP.budget) return {code};
      if (code === STOP.compile) return {code};
      if (code === STOP.exit) return {code, exit: e.sods_exit()};
    }
    return { code, exit: code === STOP.exit ? e.sods_exit() : null, pc: BigInt.asUintN(64, e.sods_pc()),
      flags: BigInt.asUintN(64, e.sods_flags()), fault: BigInt.asUintN(64, e.sods_fault_address()),
      ...(code === STOP.cutRefused ? {cutRefusal: cutReasons[e.sods_cut_refusal?.() ?? 0] ?? 'unknown'} : {}),
    } as RunResult;
  }
  return {
    start, restoreLearning, collect, serviceCatalog, saveCode,
    enableEntry() {
      if (e.sods_entry_enable && e.sods_entry_enable() !== 1) throw Error('entry not available');
    },
    nextGrant() {
      return (e.sods_next_grant?.() ?? 0) >>> 0;
    },
    startupGrant() {
      // The admitted entry's real start count is the only work estimate
      // available before execution; don't cut a short static prefix into
      // calibration probes.
      return Math.max(1, e.sods_entry_work?.(0)! >>> 0);
    },
    entryWork() {
      return Object.fromEntries(['starts','fetched','decoded','emitted','edges','codeBytes','calls','retired']
        .map((key,i)=>[key, e.sods_work(workIndex.entryMetrics + i)]));
    },
    releaseLearning,

    mapped(space: MappedSpace,entry: bigint,stack: bigint,observe: MemoryObserver) {
      const bridge=new WebAssembly.Instance(memoryBridge(),{memory:memoryBindings(space,memory,observe)});
      const slots=bindingNames.map(name=>{const slot=e.__indirect_function_table.grow(1);e.__indirect_function_table.set(slot,bridge.exports[name] as Function);return slot;});
      if(e.sods_mapped_new(entry,stack,...(slots as [number, number, number, number, number]))!==1)throw new RangeError('mapped executable address profile');
    },
    context() {
      const words=Array.from({length:52},(_,i)=>BigInt.asUintN(64,e.sods_context_word(i)));
      return Object.freeze({gpr:Object.freeze(words.slice(0,16)),pc:words[16],rflags:words[17],fsBase:words[18],mxcsr:Number(words[19]),xmm:Object.freeze(words.slice(20))});
    },
    enter(state: MappedContext) {
      if(!state || !Array.isArray(state.gpr) || state.gpr.length!==16 || !Array.isArray(state.xmm) || state.xmm.length!==32 || !Number.isInteger(state.mxcsr) || state.mxcsr<0 || state.mxcsr>0xffff)
        throw new TypeError('invalid mapped context');
      const words=[...state.gpr,state.pc,state.rflags,state.fsBase,BigInt(state.mxcsr),...state.xmm];
      if(words.some(v=>typeof v!=='bigint'||v<0n||v>0xffffffffffffffffn))throw new RangeError('context values must be u64');
      const data=new Uint8Array(52*8),view=new DataView(data.buffer);
      words.forEach((v,i)=>view.setBigUint64(i*8,v,true));input(data);
      if(e.sods_mapped_enter(e.sods_owner())!==1)throw new RangeError('mapped context is outside the admitted address profile');
    },
    discard() {local=undefined;releaseLearning();try{e.sods_discard();}finally{for(const slot of [...ownedSlots])release(slot);}},
    linkedEntries() {
      const enable = e.sods_linked_entries;
      // An admitted older compiler has the ordinary entry generator only.
      if (enable === undefined) return compileEntries();
      if (enable() !== 1) throw new Error('source linker not available');
    },
    /** Links the owner resolved for generated transfers. */
    linkResolutions() { return BigInt.asUintN(64, e.sods_work(workIndex.linkResolutions)); },
    preparationDecoded(){return typeof e.sods_linked_entries==='function'?e.sods_work(workIndex.preparedDecodes):undefined;},
    compileEntries,
    externalCalls() {
      if (e.sods_external_calls() !== 1) throw new Error("execution already started");
    },
    syscall<Next>(next: () => Next) {
      const owner = e.sods_owner(), ticket = e.sods_call_ticket();
      if (ticket === 0n) throw new Error("no pending syscall");
      const check = () => {
        if (e.sods_call_check(owner, ticket) !== 1) throw new Error("syscall owner has resumed");
      };
      const address = (value: bigint) => {
        if (typeof value !== "bigint" || value < 0n || value > 0xffffffffffffffffn)
          throw new RangeError("guest address must be u64");
      };
      const size = (value: number) => {
        if (!Number.isSafeInteger(value) || value < 0 || value > 0xffffffff)
          throw new RangeError("byte length must be u32");
      };
      const memoryView: UserMemory = Object.freeze({
        check,
        prefix(at: bigint, length: number, access: "read" | "write") {
          check(); address(at); size(length);
          if (access !== "read" && access !== "write") throw new TypeError("access must be read or write");
          const result = e.sods_call_prefix(owner,ticket,at,length,access === "read" ? 1 : 2);
          if (result < 0n) throw new Error("syscall owner has resumed");
          return Number(result);
        },
        copyIn(at: bigint, length: number) {
          check(); address(at); size(length);
          if (e.sods_call_copy_in(owner,ticket,at,length) !== 1) throw new RangeError("unreadable guest bytes");
          return new Uint8Array(memory.buffer,e.sods_input_pointer()>>>0,length).slice();
        },
        copyOut(at: bigint, bytes: Uint8Array) {
          check(); address(at);
          if (!(bytes instanceof Uint8Array)) throw new TypeError("expected bytes");
          input(bytes);
          if (e.sods_call_copy_out(owner,ticket,at) !== 1) throw new RangeError("unwritable guest bytes");
        }
      });
      const field = (i: number) => BigInt.asUintN(64,e.sods_call_field(i));
      return Object.freeze({
        kind:"syscall", number:field(0), args:Object.freeze([1,2,3,4,5,6].map(field)),
        nextPC:field(7), fsBase:field(8), memory:memoryView,
        resume(result: bigint, {fsBase}: {fsBase?: bigint}={}) {
          check();
          if (typeof result !== "bigint" || result < -0x8000000000000000n || result > 0xffffffffffffffffn)
            throw new RangeError("syscall result must fit one word");
          if (fsBase !== undefined) address(fsBase);
          if (e.sods_call_resume(owner,ticket,result,fsBase === undefined ? 0 : 1,fsBase ?? 0n) !== 1)
            throw new Error("syscall owner has resumed");
          return next();
        },
        exit(code: number) {
          check();
          if (!Number.isInteger(code) || code < 0 || code > 255) throw new RangeError("exit status must be a byte");
          if (e.sods_call_exit(owner,ticket,code) !== 1) throw new Error("syscall owner has resumed");
          return Object.freeze({kind:"exit",status:code});
        }
      });
    },
    load(bytes: Uint8Array, { argv = ["guest"], env = [], random = new Uint8Array(16) }: Pick<ProcessInput, "argv" | "env"> & {random?: Uint8Array} = {}) {
      if (!(bytes instanceof Uint8Array) || bytes.length === 0) throw new TypeError("expected ELF bytes");
      const process = processInput(argv, env, random);
      // Allocation refusal leaves the previous owner and its functions intact.
      input(bytes);
      local=undefined;
      const accepted = e.sods_load(); // Discards the old Rust owner, even on refusal.
      for (const slot of ownedSlots) release(slot);
      if (accepted !== 1) throw new Error("unsupported ELF image");
      try {
        input(process);
        if (e.sods_start() !== 1) throw new Error("invalid process inputs");
      } catch (error) {
        e.sods_discard();
        throw error;
      }
    },
    grant(path: string, mode: number, bytes: Uint8Array = new Uint8Array()) {
      if (typeof path !== "string" || !Number.isInteger(mode) || mode < 0 || mode > 0xffffffff || !(bytes instanceof Uint8Array))
        throw new TypeError("invalid input entry");
      const name = new TextEncoder().encode(path), data = new Uint8Array(12 + name.length + bytes.length);
      const view = new DataView(data.buffer);
      view.setUint32(0, mode, true);
      view.setUint32(4, name.length, true);
      view.setUint32(8, bytes.length, true);
      data.set(name, 12);
      data.set(bytes, 12 + name.length);
      input(data);
      const result = e.sods_grant();
      if (result !== 0n) throw new Error(`input entry rejected: ${result}`);
    },
    // Actual execution work, including partial REP; unrelated to Image units.
    executionUnits() {
      const units=e.sods_work(workIndex.units);
      return units<0n?BigInt.asUintN(64,units):units;
    },
    run(budget: number, cooperative = false) { return drive(budget, cooperative); },
    [ownedDrive](budget: number, unitsAtEntry: bigint) { return drive(budget, true, unitsAtEntry); },
    pendingModule() {
      return new Uint8Array(memory.buffer, e.sods_loop_pointer() >>> 0, e.sods_loop_length() >>> 0).slice();
    },
    preparePending,
    async compilePending(check?: () => void) {
      const pending=preparePending();
      if(!pending)return false;
      if('bind' in pending)return pending.bind(check);
      return (await pending).bind(check);
    },
    entry(pc: bigint) {
      if (typeof pc !== "bigint" || pc < 0n || pc > 0xffffffffffffffffn) throw new RangeError("guest address");
      return { generation: BigInt.asUintN(64, e.sods_entry_generation(pc)), artifact: BigInt.asUintN(64, e.sods_entry_artifact(pc)) };
    },
    resources() { return { memoryBytes: e.memory.buffer.byteLength, compilations, loopSlots: ownedSlots.size, tableSlots: e.__indirect_function_table.length }; },
    register(index: number) {
      if (!Number.isInteger(index) || index < 0 || index > 15) throw new RangeError("register index");
      return BigInt.asUintN(64, e.sods_register(index));
    },
    // Image observations need five counters, not the full diagnostic snapshot.
    // Only linked preparation counts decodes separately from initial execution.
    imageWork(dynamicPreparation: boolean): WorkSnapshot {
      const prepared = dynamicPreparation ? this.preparationDecoded() : undefined;
      return {
        requests: BigInt.asUintN(64, e.sods_work(workIndex.regionRequests)),
        units: BigInt.asUintN(64, e.sods_work(workIndex.regionBuilds)),
        decoded: prepared === undefined ? BigInt.asUintN(64, e.sods_work(workIndex.decoded)) : prepared,
        emitted: BigInt.asUintN(64, e.sods_work(workIndex.emittedInstructions)),
        links: BigInt.asUintN(64, e.sods_work(workIndex.regionBindings)),
      };
    },
    work() { return Object.fromEntries(counters.map((name, index) => [name, BigInt.asUintN(64, e.sods_work(index))])) as Record<typeof counters[number], bigint>; }
  };
}
