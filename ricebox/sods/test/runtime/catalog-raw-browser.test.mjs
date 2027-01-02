import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync,readdirSync,mkdtempSync,mkdirSync,rmSync} from 'node:fs';
import {createServer} from 'node:http';
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
const src=new URL('../../src/',import.meta.url),compiler=readFileSync(process.env.SODS_WASM);
const page=`<!doctype html><script type=module>
try{
 const lock='catalog-raw-owner';const worker=new Worker('/worker.mjs',{type:'module'});let prepared=0;
 const result=await new Promise((resolve,reject)=>{worker.onerror=e=>reject(Error(e.message));worker.onmessage=async({data})=>{if(data.kind==='prepared'){prepared++;worker.postMessage('stop');}else if(data.kind==='error')reject(Error(data.error));else if(data.kind==='result')resolve(data.result);};});
 let held=false;await navigator.locks.request(lock,{ifAvailable:true},l=>{held=l===null;});if(!held)throw Error('live worker lock missing');
 worker.terminate();let released=false;for(let i=0;i<100&&!released;i++){await navigator.locks.request(lock,{ifAvailable:true},l=>{released=l!==null;});if(!released)await new Promise(r=>setTimeout(r,10));}
 if(!released||prepared!==1)throw Error('retirement or real Stop missing');await fetch('/result',{method:'POST',body:JSON.stringify({prepared,released,result},(_,v)=>typeof v==='bigint'?v.toString():v)});
}catch(e){await fetch('/result',{method:'POST',body:JSON.stringify({error:e.stack})});}
</script>`;
const worker=`import {verifyCatalogRaw} from '/tests/catalog-raw-cases.mjs';
await navigator.locks.request('catalog-raw-owner',async()=>{
try{const get=async p=>new Uint8Array(await(await fetch(p)).arrayBuffer());
const result=await verifyCatalogRaw(await get('/compiler'),{direct:await get('/direct'),cold:await get('/cold')},()=>new Promise(resolve=>{onmessage=({data})=>{if(data!=='stop')throw Error('Stop');resolve();};postMessage({kind:'prepared'});}));postMessage({kind:'result',result});await new Promise(()=>{});
}catch(e){postMessage({kind:'error',error:e.stack});}});`;
test('real isolated Chromium raw Catalog, exact output, finite prefix and actual Stop retirement',{timeout:18000},async()=>{
 const files=new Map([['/',['text/html',page]],['/worker.mjs',['text/javascript',worker]],['/compiler',['application/wasm',compiler]],['/direct',['application/octet-stream',readFileSync(process.env.CATALOG_FIXTURES+'/direct')]],['/cold',['application/octet-stream',readFileSync(process.env.CATALOG_FIXTURES+'/cold')]],['/tests/catalog-raw-cases.mjs',['text/javascript',readFileSync(new URL('./catalog-raw-cases.mjs',import.meta.url))]],['/tests/region-compiler.mjs',['text/javascript',readFileSync(new URL('./region-compiler.mjs',import.meta.url))]],...readdirSync(src).filter(f=>f.endsWith('.mjs')).map(f=>['/src/'+f,['text/javascript',readFileSync(new URL(f,src))]])]);
 let resolve,reject;const result=new Promise((yes,no)=>{resolve=yes;reject=no;});
 const server=createServer(async(req,res)=>{if(req.method==='POST'&&req.url==='/result'){const chunks=[];for await(const b of req)chunks.push(b);res.end('ok');resolve(JSON.parse(Buffer.concat(chunks)));return;}const item=files.get(req.url);if(!item){res.writeHead(404).end();return;}res.writeHead(200,{'content-type':item[0],'cross-origin-opener-policy':'same-origin','cross-origin-embedder-policy':'require-corp','cache-control':'no-store'}).end(item[1]);});
 server.listen(0,'127.0.0.1');await once(server,'listening');
 const dir=mkdtempSync(join(tmpdir(),'rc-')),env={...process.env};for(const [key,name]of [['HOME','h'],['TMPDIR','t'],['XDG_CONFIG_HOME','c'],['XDG_CACHE_HOME','a'],['XDG_RUNTIME_DIR','r']]){env[key]=join(dir,name);mkdirSync(env[key],{mode:0o700});}delete env.DISPLAY;delete env.WAYLAND_DISPLAY;env.DBUS_SESSION_BUS_ADDRESS='unix:path=/nonexistent';env.GTK_USE_PORTAL='0';
 const chrome=process.env.CHROMIUM||'chromium',version=execFileSync(chrome,['--version'],{env,encoding:'utf8'}).trim();let stderr='';
 const child=spawn(chrome,['--headless','--disable-gpu','--disable-dev-shm-usage','--disable-background-networking','--no-first-run','--no-default-browser-check','--disable-sync','--disable-breakpad','--disable-crash-reporter','--password-store=basic','--user-data-dir='+join(dir,'p'),'http://127.0.0.1:'+server.address().port],{env,detached:true,stdio:['ignore','ignore','pipe']});child.stderr.on('data',b=>stderr=(stderr+b).slice(-4000));child.on('error',reject);
 const deadline=setTimeout(()=>reject(Error('15s actual-browser deadline '+stderr)),15000);
 try{const out=await result;assert.equal(out.error,undefined);assert.equal(out.prepared,1);assert.equal(out.released,true);assert.equal(out.result.length,7);console.log(JSON.stringify({version,...out}));}finally{clearTimeout(deadline);const ended=child.exitCode===null&&child.signalCode===null?once(child,'close'):undefined;try{process.kill(-child.pid,'SIGTERM');}catch{}await ended;await new Promise(r=>server.close(r));rmSync(dir,{recursive:true,force:true});}
});
