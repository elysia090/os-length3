import {readFileSync, writeFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
const [wasm,elf,out]=process.argv.slice(2);
const src=readFileSync(wasm), input=readFileSync(elf);
const sha=x=>createHash('sha256').update(x).digest('hex');
const module=new WebAssembly.Module(src);
assert.deepEqual(WebAssembly.Module.imports(module),[]);
const x=new WebAssembly.Instance(module).exports;
const initial=x.memory.buffer.byteLength/65536;
const p=x.sods_alloc(input.length)>>>0;
assert(p>0);
new Uint8Array(x.memory.buffer).set(input,p);
assert.equal(x.sods_translate(p,input.length),0);
const a=x.sods_output_ptr()>>>0,n=x.sods_output_len()>>>0;
const result=Buffer.from(new Uint8Array(x.memory.buffer,a,n));
const target=new WebAssembly.Module(result);
writeFileSync(out,result);
console.log(JSON.stringify({translator:sha(src),translator_exports:WebAssembly.Module.exports(module),
  guest:sha(input),guestBytes:input.length,translatedBytes:n,translation:sha(result),
  state_sha:sha(new Uint8Array(x.memory.buffer)),
  memory_pages:{initial,final:x.memory.buffer.byteLength/65536},
  allocation:p,output:a,guest_imports:WebAssembly.Module.imports(target),
  guest_exports:WebAssembly.Module.exports(target)},null,2));
