import {Worker} from 'node:worker_threads';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {once} from 'node:events';
test('real Node Worker Stop/discard precedes late binding; physical retirement is awaited',{timeout:15000},async()=>{
 const dir=process.env.CATALOG_FIXTURES;
 const w=new Worker(new URL('./catalog-raw-worker.mjs',import.meta.url),{workerData:{compiler:await readFile(process.env.SODS_WASM),fixtures:{direct:await readFile(dir+'/direct'),cold:await readFile(dir+'/cold')}}});
 const exit=once(w,'exit');let prepared=0,result;
 w.on('message',m=>{if(m.kind==='prepared'){prepared++;w.postMessage('stop');}else if(m.kind==='result')result=m.result;});
 const [code]=await exit;assert.equal(code,0);assert.equal(prepared,1);assert.equal(result.at(-1).case,'discard-late-completion');console.log(JSON.stringify({kind:'node-worker',prepared,physicalExit:code,cases:result.length}));
});
