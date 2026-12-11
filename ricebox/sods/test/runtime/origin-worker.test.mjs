import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {readFile,mkdtemp,rm} from 'node:fs/promises';
import {createServer} from 'node:http';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';

const ui=new URL('./origin-cases.mjs',import.meta.url);
const compiler=await readFile(process.env.SODS_WASM), elf=await readFile(process.env.CATALOG_FIXTURES+'/cold');
test('isolated real Chromium checks the same raw Wasm producers under a self-only worker policy',{timeout:18000},async()=>{
 const source=new URL('../../src/',import.meta.url),dir=await mkdtemp(join(tmpdir(),'origin-'));
 const worker="import {verifyOrigin} from '/tests/origin-cases.mjs';try{const get=async p=>new Uint8Array(await(await fetch(p)).arrayBuffer());postMessage(await verifyOrigin(await get('/compiler'),await get('/elf')));}catch(e){postMessage({error:e.stack});}";
 const page="const w=new Worker('/worker.mjs',{type:'module'});w.onmessage=e=>{w.terminate();fetch('/done',{method:'POST',body:JSON.stringify(e.data)});};w.onerror=e=>fetch('/done',{method:'POST',body:JSON.stringify({error:e.message})});";
 const assets=new Map([['/',['text/html','<script type=module src="/page.mjs"></script>']],['/page.mjs',['text/javascript',page]],['/worker.mjs',['text/javascript',worker]],['/tests/origin-cases.mjs',['text/javascript',await readFile(ui)]],['/compiler',['application/wasm',compiler]],['/elf',['application/octet-stream',elf]]]);
 let finish;const result=new Promise(r=>{finish=r;});
 const server=createServer(async(req,res)=>{
  if(req.url==='/done'&&req.method==='POST'){const chunks=[];for await(const b of req)chunks.push(b);res.end('ok');finish(JSON.parse(Buffer.concat(chunks)));return;}
  let pair=assets.get(req.url);if(!pair&&/^\/src\/[a-z-]+\.mjs$/.test(req.url)){try{pair=['text/javascript',await readFile(new URL(req.url.slice(5),source))];}catch{}}
  if(!pair){res.writeHead(404).end();return;}
  res.writeHead(200,{'content-type':pair[0],'cross-origin-opener-policy':'same-origin','cross-origin-embedder-policy':'require-corp','content-security-policy':"default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'"}).end(pair[1]);
 });
 let child;try{
  server.listen(0,'127.0.0.1');await once(server,'listening');
  child=spawn(process.env.CHROMIUM||'chromium',['--headless','--disable-gpu','--disable-dev-shm-usage','--no-first-run','--no-default-browser-check','--disable-background-networking','--user-data-dir='+dir,'http://127.0.0.1:'+server.address().port+'/'],{stdio:'ignore'});
  const ended=new Promise((_,reject)=>child.once('exit',(code,signal)=>reject(Error('Chromium exited: '+code+' '+signal))));
  const receipt=await Promise.race([result,ended]);assert.equal(receipt.error,undefined,receipt.error);assert.equal(receipt.seen.length,4);assert.equal(receipt.canonicalTwins,true);assert.equal(receipt.publicExit,37);
 }finally{
  if(child&&child.exitCode===null&&child.signalCode===null){const exited=once(child,'exit');child.kill();await exited;}
  server.closeAllConnections();await new Promise(res=>server.close(res));await rm(dir,{recursive:true,force:true,maxRetries:3});
 }
});
