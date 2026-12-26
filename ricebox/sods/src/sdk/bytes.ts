/** Caller bytes, copied into an engine without running caller code. */
import type {EngineExports} from './abi.ts';
import type {Bytes, CompilerInput} from './contracts.ts';

// Invoke intrinsic accessors, not caller-defined buffer/subarray hooks. The
// ArrayBuffer accessor rejects SharedArrayBuffer even from another realm.
const typed: object=Object.getPrototypeOf(Uint8Array.prototype);
const bufferOf=Object.getOwnPropertyDescriptor(typed,'buffer')!.get! as (this: Uint8Array) => ArrayBuffer;
const offsetOf=Object.getOwnPropertyDescriptor(typed,'byteOffset')!.get! as (this: Uint8Array) => number;
const lengthOf=Object.getOwnPropertyDescriptor(typed,'byteLength')!.get! as (this: Uint8Array) => number;
export const kindOf=Object.getOwnPropertyDescriptor(typed,Symbol.toStringTag)!.get! as (this: unknown) => string | undefined;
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
export function ownedBytes(bytes: unknown): Bytes {
  if (kindOf.call(bytes)!=='Uint8Array') throw new TypeError('expected bytes');
  const buffer=bufferOf.call(bytes as Uint8Array),offset=offsetOf.call(bytes as Uint8Array),length=lengthOf.call(bytes as Uint8Array);
  bufferLength.call(buffer);
  // Construction validates attachment even when detachment reported length 0.
  const view=new Uint8Array(buffer,offset,length);
  if (!length) throw new TypeError('expected nonempty attached bytes');
  return view;
}
export function transfer(exports: EngineExports, bytes: Uint8Array) {
  const pointer = exports.sods_input(bytes.length) >>> 0;
  if (!pointer) throw new RangeError('input capacity');
  new Uint8Array(exports.memory.buffer, pointer, bytes.length).set(bytes);
}

export function compileResident(input: CompilerInput): WebAssembly.Module | Promise<WebAssembly.Module> {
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
