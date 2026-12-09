// Optional real Chromium, genuine KVM and one independently assembled guest.
// No native browser substitute and no handler output manufactured in JS.
import assert from 'node:assert/strict';
import {createHash,randomBytes} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {once} from 'node:events';
import {chromium} from 'playwright';
import {compiler,input,real,sample} from './input.mjs';
const sha=b=>createHash('sha256').update(b).digest('hex');
const k=sample(),rd=randomBytes(8),cmd=Buffer.from(randomBytes(5).toString('hex')+'=case');
const oracle=real(input(k.image,rd,cmd),1024,'irq',[k.syms.irq_window,k.syms.final_hlt]),expected=oracle[3];
const worker=`import {openMachine} from '/machine.mjs';
self.onmessage=async()=>{try{
 const [core,image,initrd,commandLine]=await Promise.all(['core','image','rd','cmd'].map(async p=>new Uint8Array(await(await fetch('/'+p)).arrayBuffer())));
 const digest=async v=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',v)),x=>x.toString(16).padStart(2,'0')).join('');
 const create=await openMachine(core),m=create({profile:'ram-uart-pc-v1',frames:1024,physicalBits:39,linux:{image,initrd,commandLine}});
 const window=await m.run({untilInterruptible:true});
 if(window.status!=='interrupt-window')throw Error('guest did not open IRQ window');
 m.setIrqLine(1,true);m.setIrqLine(1,false);
 const r=await m.run(),b=Array.from({length:160},(_,i)=>m.physical8(0x60000n+BigInt(i)));
 postMessage({realm:self.constructor.name,compiler:await digest(core),image:await digest(image),window:window.ip.toString(16),status:r.status,after:r.ip.toString(16),bx:m.readGpr(3).toString(16),b});
 }catch(e){postMessage({error:String(e)})}};`;
const routes=new Map([['/',['text/html','<!doctype html><title>Kernel entry</title>']],['/worker.mjs',['text/javascript',worker]],
 ['/machine.mjs',['text/javascript',readFileSync(new URL('../../../src/machine/cpu/index.mjs',import.meta.url))]],
 ...[['core',compiler],['image',k.image],['rd',rd],['cmd',cmd]].map(([n,v])=>['/'+n,['application/octet-stream',v]])]);
const server=createServer((q,s)=>{const v=routes.get(q.url);if(!v)return s.writeHead(404).end();
 s.writeHead(200,{'Content-Type':v[0],'Cache-Control':'no-store'});s.end(v[1]);});
let browser;
try{
 if(!process.env.CHROMIUM_EXECUTABLE)throw Error('actual Chromium executable required');
 server.listen(0,'127.0.0.1');await once(server,'listening');
 browser=await chromium.launch({executablePath:process.env.CHROMIUM_EXECUTABLE,headless:true});
 const page=await browser.newPage();await page.goto('http://127.0.0.1:'+server.address().port);
 const r=await page.evaluate(async()=>{
  const w=new Worker('/worker.mjs',{type:'module'});let timer;
  try{return await new Promise((ok,no)=>{timer=setTimeout(()=>no(Error('actual Worker did not finish')),5000);
   w.onerror=e=>no(Error(e.message));w.onmessage=e=>e.data.error?no(Error(e.data.error)):ok(e.data);w.postMessage(null);});}
  finally{clearTimeout(timer);w.terminate();}
 });
 assert.deepEqual(r,{realm:'DedicatedWorkerGlobalScope',compiler:sha(compiler),image:sha(k.image),window:k.syms.irq_window.toString(16),
   status:'halt',after:(k.syms.final_hlt+1n).toString(16),bx:'25',b:[...Buffer.from(expected,'hex')]});
 console.log(JSON.stringify({chrome:browser.version(),compiler:r.compiler,image:r.image,guestIRQ:true,kvmObservationBytes:r.b.length,guestBX:37,status:r.status}));
}finally{if(browser)await browser.close();server.close();}
