// Observable cooperative Stop using the exact original fragment Worker/guest.
// This does not replace the original fragment-count/module-shape assertions.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {readFileSync,readdirSync,mkdtempSync,mkdirSync,rmSync} from 'node:fs';
import {join,dirname} from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {createHash} from 'node:crypto';
const here=dirname(fileURLToPath(import.meta.url));
const sha=value=>createHash('sha256').update(value).digest('hex');
const page=`import {exerciseFragments} from '/test/fragment-budget.mjs';
try {
 if(!crossOriginIsolated)throw Error('expected isolated browser');
 const fragments=await exerciseFragments();
 await fetch('/result',{method:'POST',body:JSON.stringify({fragments,isolated:crossOriginIsolated,userAgent:navigator.userAgent})});
} catch(error) {await fetch('/result',{method:'POST',body:JSON.stringify({error:String(error),stack:error.stack})});}`;
export async function browserCheckpoint(entry,compiler,fixtures) {
  const work=mkdtempSync(join(tmpdir(),'tr-'));
  const env={...process.env,HOME:join(work,'h'),TMPDIR:join(work,'t'),XDG_CONFIG_HOME:join(work,'c'),XDG_CACHE_HOME:join(work,'a'),XDG_RUNTIME_DIR:join(work,'r'),DBUS_SESSION_BUS_ADDRESS:'unix:path=/nonexistent',GTK_USE_PORTAL:'0'};
  for(const name of ['HOME','TMPDIR','XDG_CONFIG_HOME','XDG_CACHE_HOME','XDG_RUNTIME_DIR'])mkdirSync(env[name],{mode:0o700});
  delete env.DISPLAY;delete env.WAYLAND_DISPLAY;delete env.CHROME_USER_DATA_DIR;
  const assets=new Map([
    ['/', ['text/html',"<!doctype html><script type=module src='/page.mjs'></script>"]],
    ['/page.mjs',['text/javascript',page]],
    ['/translator.wasm',['application/wasm',compiler]],
    ...Object.entries(fixtures).map(([name,elf])=>['/elf/'+name,['application/octet-stream',elf]]),
    ['/test/fragment-budget.mjs',['text/javascript',readFileSync(join(here,'fragment-budget.mjs'))]],
    ...readdirSync(dirname(entry)).filter(name=>name.endsWith('.mjs')).map(name=>['/src/'+name,['text/javascript',readFileSync(join(dirname(entry),name))]])
  ]);
  let child,server,deadline,stderr='';
  try {
    let resolve,reject;const result=new Promise((yes,no)=>{resolve=yes;reject=no;});
    server=createServer(async(req,res)=>{
      try {
        if(req.headers.host!=='127.0.0.1:'+server.address().port){res.writeHead(400).end();return;}
        if(req.method==='GET'&&assets.has(req.url)){
          const [type,body]=assets.get(req.url);res.writeHead(200,{'content-type':type,'cache-control':'no-store','cross-origin-opener-policy':'same-origin','cross-origin-embedder-policy':'require-corp','content-security-policy':"default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'"}).end(body);return;
        }
        if(req.method==='POST'&&req.url==='/result'){
          const chunks=[];let size=0;for await(const b of req){size+=b.length;if(size>65536)throw Error('receipt size');chunks.push(b);}
          const value=JSON.parse(Buffer.concat(chunks));res.end('ok');resolve(value);return;
        }
        res.writeHead(404).end();
      }catch(error){res.writeHead(400).end();reject(error);}
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const binary=process.env.CHROMIUM||'chromium',version=execFileSync(binary,['--version'],{env,encoding:'utf8'}).trim();
    child=spawn(binary,['--headless','--no-first-run','--no-default-browser-check','--noerrdialogs','--disable-dev-shm-usage','--disable-gpu','--disable-sync','--disable-background-networking','--disable-component-update','--disable-breakpad','--disable-crash-reporter','--password-store=basic','--user-data-dir='+join(work,'p'),'http://127.0.0.1:'+server.address().port+'/'],{env,detached:true,stdio:['ignore','ignore','pipe']});
    child.stderr.on('data',b=>{stderr=(stderr+b).slice(-4500);});
    child.on('error',reject);child.on('exit',(code,signal)=>reject(Error('early Chromium exit '+code+'/'+signal+' '+stderr)));
    deadline=setTimeout(()=>reject(Error('outer transport browser deadline; '+stderr)),18000);
    const value=await result;assert.equal(value.error,undefined,value.stack);assert.equal(value.isolated,true);
    assert.match(value.userAgent,/Chrom(?:e|ium)\//);
    const {stopped,restarted,large,shapeStop,shapeRestart}=value.fragments;
    const armed=[1,[65,82,77,33,10]],done=[1,[68,79,78,69,10]];
    for(const result of [stopped,shapeStop]) {
      assert.equal(result.kind,'stop');assert.deepEqual(result.writes,[armed]);
      assert.ok(result.armed>0&&result.observed>=result.armed&&result.observed-result.armed<=64);
    }
    for(const result of [restarted,shapeRestart]) {
      assert.equal(result.kind,'exit');assert.equal(result.status,37);
      assert.deepEqual(result.writes,[armed,done]);
    }
    assert.equal(large.kind,'exit');assert.equal(large.status,37);assert.deepEqual(large.writes,[]);
    // Exact original representation/count assertions remain in browser-worker.
    // Report the real numbers here; this witness only closes observable Stop.
    return {...value,version};
  }finally{
    clearTimeout(deadline);
    if(child?.pid){try{process.kill(-child.pid,'SIGTERM');}catch{}if(child.exitCode===null&&child.signalCode===null)await Promise.race([once(child,'exit').catch(()=>{}),new Promise(r=>setTimeout(r,500))]);try{process.kill(-child.pid,'SIGKILL');}catch{}}
    if(server){server.closeAllConnections();server.close();}
    rmSync(work,{recursive:true,force:true,maxRetries:3,retryDelay:100});
  }
}
