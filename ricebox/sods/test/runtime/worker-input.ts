import assert from 'node:assert/strict';
import {parentPort, workerData} from 'node:worker_threads';

export function workerFixture() {
  assert(parentPort, 'run as an actual Node Worker');
  const input: unknown = workerData;
  assert(input !== null && typeof input === 'object' && 'compiler' in input && 'elf' in input);
  assert(input.compiler instanceof WebAssembly.Module && input.elf instanceof Uint8Array);
  return { port: parentPort, compiler: input.compiler, elf: input.elf };
}
