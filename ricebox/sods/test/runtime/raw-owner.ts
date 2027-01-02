import assert from 'node:assert/strict';
import {wasmGlobalNumber, wasmMemory, wasmTable} from './startup-observation.ts';

interface RawOwnerBindings {
  memory: WebAssembly.Memory;
  __indirect_function_table: WebAssembly.Table;
  lengths: WebAssembly.Global<'i32'>;
  strings(bytes: number): number;
  run(argc: number, envc: number, size: number, lo: bigint, hi: bigint): number;
  sods_learning_export(plan: number): number;
  sods_input_pointer(): number;
  sods_loop_pointer(): number;
  sods_loop_length(): number;
  sods_loop_request(): bigint;
  sods_pc(): bigint;
  sods_discard(): void;
  sods_work(index: number): bigint;
}
const functions = ['strings', 'run', 'sods_learning_export', 'sods_input_pointer', 'sods_loop_pointer',
  'sods_loop_length', 'sods_loop_request', 'sods_pc', 'sods_discard', 'sods_work'] as const;

/** The known linked program ABI. Verify the actual root has every export this fixture drives. */
export function rawOwner(exports: WebAssembly.Exports): WebAssembly.Exports & RawOwnerBindings {
  wasmMemory(exports);
  wasmTable(exports);
  wasmGlobalNumber(exports, 'lengths');
  for (const name of functions) assert(typeof exports[name] === 'function', `expected raw owner export ${name}`);
  return exports as WebAssembly.Exports & RawOwnerBindings;
}
