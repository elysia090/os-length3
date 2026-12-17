// Resolve the private measurement target from this exact build's linker map.
// The extra map must not change one byte of the production resident module.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {readFile,writeFile} from 'node:fs/promises';
import {locateFunction} from './wasm-functions.mjs';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
const [cargo,buildArgument]=process.argv.slice(2),build=resolve(buildArgument);
const root=fileURLToPath(new URL('../../',import.meta.url));
const wasm=join(build,'wasm32-unknown-unknown/release/sods.wasm');
const before=await readFile(wasm),mapPath=join(build,'access-meter.map');
const result=spawnSync(cargo,['rustc','--manifest-path',join(root,'Cargo.toml'),
  '--frozen','--offline','--release','--target','wasm32-unknown-unknown',
  '--target-dir',build,'--','-C',`link-arg=--Map=${mapPath}`],{
  stdio:'inherit',env:{...process.env,CARGO_ENCODED_RUSTFLAGS:undefined,
  RUSTFLAGS:'-C link-arg=--export-table -C link-arg=--growable-table -C link-arg=--export=sods_lengths'}});
assert.ifError(result.error);assert.equal(result.status,0);
const bytes=await readFile(wasm);assert.deepEqual(bytes,before,'measurement map leaves production Wasm unchanged');
const map=await readFile(mapPath,'utf8');
const selected={...locateFunction(bytes,map,/_ZN4sods6memory6Memory12syscall_span/),
  lengthParameter:3,accessParameter:4};
await writeFile(join(build,'access-meter.json'),JSON.stringify(selected,null,2)+'\n');
console.log('checked syscall span identity:',selected.bodySha256);
const loader={...locateFunction(bytes,map,/_ZN4sods6memory6Memory18initialize_payload/),lengthParameter:5};
assert.deepEqual(loader.args,[0x7f,0x7f,0x7f,0x7f,0x7f,0x7f]);
assert.deepEqual(loader.results,[0x7f]);
await writeFile(join(build,'loader-meter.json'),JSON.stringify(loader,null,2)+'\n');
console.log('checked file payload identity:',loader.bodySha256);

const clock=locateFunction(bytes,map,/_ZN4sods6memory6Memory13timespec_span/);
assert.deepEqual(clock.args,[0x7f,0x7f,0x7e]);
assert.deepEqual(clock.results,[]);
console.log('checked time copy identity:',clock);
await writeFile(join(build,'clock-meter.json'),JSON.stringify(clock,null,2)+'\n');
