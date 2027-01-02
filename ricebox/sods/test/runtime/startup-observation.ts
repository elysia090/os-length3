import assert from 'node:assert/strict';
import type {TestContext} from 'node:test';

type ExportView = Readonly<Record<string,unknown>>;
type AbiArg = number | bigint;

/** Observe the actual owner at the WebAssembly Instance boundary. */
export function mockInstance(
  t: TestContext,
  observe: (
    module: WebAssembly.Module,
    imports: WebAssembly.Imports | undefined,
    instantiate: () => WebAssembly.Instance,
  ) => {readonly exports: ExportView},
) {
  const Native = WebAssembly.Instance;
  return t.mock.method(WebAssembly,'Instance',function(module: WebAssembly.Module, imports?: WebAssembly.Imports) {
    return observe(module,imports,()=>new Native(module,imports));
  });
}

export function captureDirect(t: TestContext) {
  let owner: WebAssembly.Exports | undefined;
  const peers: WebAssembly.Module[] = [];
  mockInstance(t,(module, imports, instantiate)=>{
    if (imports?.entry) peers.push(module);
    const instance=instantiate();
    if (isDirect(instance.exports)) owner=instance.exports;
    return instance;
  });
  return {
    peers,
    owner() {
      assert(owner,'expected the real Direct owner');
      return owner;
    },
  };
}

export function isDirect(exports: ExportView): boolean {
  return typeof exports.sods_prepare_direct_v1 === 'function';
}

export function wasmNumber(exports: ExportView, name: string, ...args: AbiArg[]): number {
  const fn=exports[name];
  assert(typeof fn === 'function',`missing Wasm export: ${name}`);
  // These tests must observe the real machine word type, not coerce partial
  // fixture values into the expected receipt.
  const result: unknown=Reflect.apply(fn,undefined,args);
  assert(typeof result === 'number',`expected an i32 result from ${name}`);
  return result;
}

export function wasmWord(exports: ExportView, name: string, ...args: AbiArg[]): bigint {
  const fn=exports[name];
  assert(typeof fn === 'function',`missing Wasm export: ${name}`);
  const result: unknown=Reflect.apply(fn,undefined,args);
  assert(typeof result === 'bigint',`expected an i64 result from ${name}`);
  return result;
}

export function wasmVoid(exports: ExportView, name: string, ...args: AbiArg[]): void {
  const fn=exports[name];
  assert(typeof fn === 'function',`missing Wasm export: ${name}`);
  assert.equal(Reflect.apply(fn,undefined,args),undefined,`expected no Wasm result from ${name}`);
}

export function wasmMemory(exports: ExportView): WebAssembly.Memory {
  const memory=exports.memory;
  assert(memory instanceof WebAssembly.Memory);
  return memory;
}

export function wasmTable(exports: ExportView): WebAssembly.Table {
  const table=exports.__indirect_function_table;
  assert(table instanceof WebAssembly.Table);
  return table;
}

export function wasmGlobalNumber(exports: ExportView, name: string): number {
  const global = exports[name];
  assert(global instanceof WebAssembly.Global && typeof global.value === 'number', `expected i32 global ${name}`);
  return global.value;
}
export function wasmGlobalWord(exports: ExportView, name: string): bigint {
  const global = exports[name];
  assert(global instanceof WebAssembly.Global && typeof global.value === 'bigint', `expected i64 global ${name}`);
  return global.value;
}

/** Native fixture files are ordinary ArrayBuffers, not shared inputs. */
export function fixtureBytes(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const buffer=bytes.buffer;
  assert(buffer instanceof ArrayBuffer);
  return new Uint8Array(buffer,bytes.byteOffset,bytes.byteLength);
}
