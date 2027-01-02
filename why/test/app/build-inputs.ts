import {CORE_INPUTS} from '../../build/core-wasm.ts';

// The selftest's browser build includes the same Rust inputs as the normal
// build, plus its frontend, build adapters and portable execution dependencies.
export const BROWSER_INPUTS = [...CORE_INPUTS, 'why/app', 'why/build', 'why/VERSION',
  'package.json', 'package-lock.json', 'wrangler.toml', 'ricebox/sods/src', 'ricebox/host',
  'ricebox/everyday/look', 'ricebox/everyday/terminal', 'ricebox/distribution/runtime', 'ricebox/distribution/format',
  'ricebox/distribution/build', 'ricebox/distribution/host', 'ricebox/muk/src', 'ricebox/toolchain'];
