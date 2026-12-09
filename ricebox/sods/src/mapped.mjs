import {taskContext} from './task-context.mjs';
import { memoryAt, syscallStop } from './user-stop.mjs';

const u64 = x => BigInt.asUintN(64, x);
const mapped = x => typeof x === 'bigint' && x >= 0n && x < (1n << 32n);
const MAX_BLOCKS = 32768;
// Pass this borrowed compiler view directly to WebAssembly.compile: it takes
// its own snapshot synchronously, before the next emitter can reuse the buffer.
function resultView(cc, size) {
  if (!size) throw new RangeError('mapped code exceeds translation capacity');
  return new Uint8Array(cc.memory.buffer, cc.output(), size);
}

/** Translate only the bounded instruction window of the live RX grant.
 * The core's private PC index and table do not share any guest bytes. */
export async function openMapped(translator, {readTsc = () => BigInt(Math.floor(performance.now()*1e6))} = {}) {
  // One virtual GHz, monotonic and local to this clock domain. Not UTC
  // and never a count of callbacks or translations.
  if (typeof readTsc !== 'function') throw new TypeError('monotonic TSC source required');
  let previousTick = 0n;
  function ticks() {
    const tick=readTsc();
    if (typeof tick !== 'bigint' || tick < previousTick || tick >= (1n<<64n)) throw new RangeError('invalid virtual TSC');
    previousTick=tick; return tick;
  }
  const factory = translator instanceof WebAssembly.Module ? translator : await WebAssembly.compile(translator);
  const cc = new WebAssembly.Instance(factory).exports;
  const capacity = cc.mappedCapacity();
  const [coreModule, stringsModule] = await Promise.all([
    WebAssembly.compile(resultView(cc, cc.mappedCore())),
    WebAssembly.compile(resultView(cc, cc.mappedStrings())),
  ]);
  const modules = new WeakMap();
  function compile(grant, epoch, pc) {
    let parts = modules.get(grant);
    if (!parts) modules.set(grant, parts = new Map());
    let promise = parts.get(pc);
    if (!promise) {
      const window = grant.window(epoch, pc, capacity);
      if (!(window instanceof Uint8Array) || !window.length || window.length > capacity)
        throw new RangeError('invalid mapped instruction window');
      new Uint8Array(cc.memory.buffer, cc.output(), window.length).set(window);
      promise = WebAssembly.compile(resultView(cc, cc.mappedBlock(pc, window.length)));
      parts.set(pc, promise);
    }
    return promise;
  }
  return function startMapped(space, {entry, stack, budget = 4096}) {
    const memory=space.memory;
    // The ordinary RMW sequences have one task and unshared RAM. A shared
    // Wasm memory cannot silently enroll in that contract.
    const backing=Object.getOwnPropertyDescriptor(WebAssembly.Memory.prototype,'buffer').get.call(memory);
    Object.getOwnPropertyDescriptor(ArrayBuffer.prototype,'byteLength').get.call(backing);
    if (!mapped(entry) || !mapped(stack) || stack < 128n || !space.permits(stack - 128n, 128n, 'write') ||
        !Number.isInteger(budget) || budget < 1 || budget > 0x7fffffff)
      throw new RangeError('invalid mapped process entry, stack or budget');
    const regs = Object.create(null), lanes = Object.create(null), word = n => new WebAssembly.Global({value:'i64',mutable:true}, n);
    for (let i=0;i<17;i++) regs['g'+i] = word(i === 4 ? stack : i === 16 ? 0x202n : 0n);
    regs.g21 = word(0n); // FS base, shared with every fragment of this task
    const core = new WebAssembly.Instance(coreModule,{regs}).exports;
    let epoch = space.generation, slots = 0;
    const stable = () => { if (space.generation !== epoch) throw new Error('mapped code changed during execution'); };
    function refresh() {
      if (epoch === space.generation) return;
      for (let i=1;i<=slots;i++) core.table.set(i,null);
      new Uint8Array(core.index.buffer).fill(0); slots=0; epoch=space.generation;
    }
    function address(va, n, mode) {
      stable(); va=u64(va);
      // The scalar/REP emitter tells the VM the exact bytes and rights.
      const read = (mode & 4) !== 0, write = (mode & 2) !== 0;
      if ((!read && !write) || (mode & ~6) || !mapped(va) || n < 0n || n > (1n<<32n)) return -1;
      if (read && !space.beginRead(va,n)) return -1;
      stable();
      if (write && !space.beginWrite(va,n)) return -1;
      stable();
      return Number(va);
    }
    const {repeat} = new WebAssembly.Instance(stringsModule,{regs,space:{memory,
      span(va, width, _backwards, mode) {
        const at = address(va,width,mode);
        // Offer just the current element: no lazy page or write-dirty side
        // effect in advance of the actual REP iteration.
        return at === -1 ? 0n : (width << 32n) | BigInt(at >>> 0);
      },
    }}).exports;
    const api = Object.assign(Object.create(null),regs,{memory,address,repeat,mxcsr:word(0x1f80n),fp64:cc.mappedFp64,fpFlags:cc.mappedFpFlags,readTsc(){ stable(); const value=ticks(); stable(); return value; },dispatch:core.dispatch,service:core.service});
    const registers=taskContext(api,lanes,word);
    const context={...registers,capture:result=>registers.capture(regs.g1.value,result),
      enter(restore) {refresh();return stop(core.dispatch(restore(),0));},
    };
    function stop(status) {
      if (status === -3) {
        const ticket=syscallStop(api, guard => memoryAt(api, () => { guard(); stable(); },
          (va, n, access) => space.permits(va, BigInt(n), access)), value => {
          refresh(); regs.g0.value = value; return stop(core.dispatch(regs.g1.value,0));
        },context);
        return Object.freeze({...ticket,stackPointer:u64(regs.g4.value)});
      }
      let live = true;
      const take = () => { if (!live) throw new Error('process stop already consumed'); live=false; };
      const pc = u64(core.pc.value), pop = core.pop.value;
      if (status === -4) return Object.freeze({kind:'timeslice',pc,
        context() {
          if(!live)throw new Error('process stop already consumed');
          // The deferred RET increment belongs to this precise continuation:
          // a signal frame records it once, as if RET had already committed.
          if(pop&&!space.find(pc,space.generation))throw new RangeError('ungranted pending return');
          return registers.capture(pc,undefined,pop);
        },
        enter(state) {const restore=registers.prepare(state);take();refresh();core.fuel.value=budget;return stop(core.dispatch(restore(),0));},
        discard:take,
        resume() {take();refresh();core.fuel.value=budget;return stop(core.dispatch(pc,pop));},
      });
      if (status !== -2) throw new Error('unexpected mapped CPU status ' + status);
      const captured = epoch;
      return Object.freeze({kind:'need-code',pc,discard:take,async resume() {
        take(); stable();
        const grant=space.find(pc,captured);
        if (!grant) throw new RangeError('ungranted mapped instruction address 0x' + pc.toString(16));
        if (slots === MAX_BLOCKS) throw new RangeError('mapped code binding limit');
        const module=await compile(grant,captured,pc);
        stable(); if (space.find(pc,captured) !== grant) throw new Error('mapped instruction grant retired');
        for (const item of WebAssembly.Module.imports(module))
          if (item.module === 'lanes' && !(item.name in lanes)) lanes[item.name]=word(0n);
        const part=new WebAssembly.Instance(module,{cpu:api,lanes});
        const slot=++slots, at=core.probe(Number(pc)), index=new DataView(core.index.buffer);
        if (slot >= core.table.length) core.table.grow(Math.min(MAX_BLOCKS + 1 - core.table.length, Math.max(32,core.table.length)));
        core.table.set(slot,part.exports.entry);
        index.setUint32(at,Number(pc),true); index.setUint32(at+4,slot,true);
        return stop(core.dispatch(pc,pop));
      }});
    }
    core.fuel.value=budget;
    return stop(core.dispatch(entry,0));
  };
}
