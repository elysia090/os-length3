import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import test from 'node:test';
import {once} from 'node:events';
import {Worker} from 'node:worker_threads';
import {verifyOrigin} from './origin-cases.mjs';
import {open} from '../../src/index.mjs';
import {assemble} from './support.mjs';
const ui=new URL('./origin-cases.mjs',import.meta.url);
const compiler=await readFile(process.env.SODS_WASM), elf=await readFile(process.env.CATALOG_FIXTURES+'/cold');

test('a normal foreign root cannot mutate a different program’s preparation catalog',async()=>{
 const proof=await verifyOrigin(compiler,elf);
 console.log(JSON.stringify(proof));
});
test('different PIE placement is rejected before a byte is copied',async()=>{
 const f=await assemble('mov $60,%eax\nmov $37,%edi\nsyscall',true);
 const translate=await open(compiler);
 const a=translate(f.bytes,{loadBias:0x100400000n}),b=translate(f.bytes,{loadBias:0x700400000n});
 const e=new WebAssembly.Instance(await b.module(),{io:{write(){assert.fail();}}}).exports;
 let reads=0;const size=e.__indirect_function_table.length;
 assert.throws(()=>a.connect({...e,sods_root_read(at){reads++;return e.sods_root_read(at);}}),err=>err instanceof TypeError&&err.message.includes('origin'));
 assert.equal(reads,0);assert.equal(e.__indirect_function_table.length,size);b.connect(e);e.sods_discard();
});

test('independent Node Worker refuses the mismatched producer and runs the right process',async()=>{
 const code="import {parentPort,workerData} from 'node:worker_threads';"+
 "const {verifyOrigin}=await import(workerData.url);parentPort.postMessage(await verifyOrigin(workerData.wasm,workerData.elf));";
 const worker=new Worker(code,{eval:true,type:'module',workerData:{url:ui.href,wasm:compiler,elf}});
 const [[result],[exit]]=await Promise.all([once(worker,'message'),once(worker,'exit')]);
 assert.equal(result.seen.length,4);assert.equal(result.retiredRefused,true);assert.equal(exit,0);
});
