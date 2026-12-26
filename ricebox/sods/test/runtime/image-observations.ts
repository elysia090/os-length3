import assert from 'node:assert/strict';
import {imageState} from '../../src/sdk/image.ts';
import type {ProgramImage} from '../../src/sdk/index.ts';
import type {PreparationCache} from '../../src/sdk/learning.ts';

export function imageLearning(image: ProgramImage): PreparationCache {
  const cache = imageState(image)?.learning;
  assert(cache, 'expected the shared catalog of this real Image');
  return cache;
}

export function learningStats(cache: PreparationCache) {
  const method = 'stats' in cache && cache.stats;
  assert(typeof method === 'function', 'expected the shared Image counter snapshot');
  const counters: unknown = Reflect.apply(method, cache, []);
  assert(counters !== null && typeof counters === 'object' && 'plans' in counters
    && 'rules' in counters && 'importRefusals' in counters);
  const {plans, rules, importRefusals} = counters;
  assert(typeof plans === 'number' && typeof rules === 'number' && typeof importRefusals === 'number');
  return {plans, rules, importRefusals};
}

/** Observe exactly the source passed to a real WebAssembly.compile mock. */
export function compilerBytes(input: BufferSource): Uint8Array<ArrayBuffer> {
  if (input instanceof ArrayBuffer) return new Uint8Array(input);
  assert(input.buffer instanceof ArrayBuffer, 'expected ordinary mutable compiler bytes');
  return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
}
