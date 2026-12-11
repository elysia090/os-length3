import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';

/** A regular-file witness always runs the canonical Sods package compiler. Mixed
 * suites may supply an independent path as a provenance assertion, not a fallback. */
export function compilerBytes(path) {
  const installed = readFileSync(createRequire(new URL('../../sods/package.json', import.meta.url)).resolve('sods/compiler.wasm'));
  if (path !== undefined && !readFileSync(path).equals(installed))
    throw new Error('the offered compiler is not the public Rust userspace compiler');
  return installed;
}
