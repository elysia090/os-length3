// Explicit optional hardware+browser acceptance; no browser substitution.
// The page driver is on the other side of a real Worker clone boundary.
import assert from 'node:assert/strict';
import {createHash,randomBytes} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {createServer} from 'node:http';import {once} from 'node:events';
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {join} from 'node:path';import {tmpdir} from 'node:os';
import {chromium} from 'playwright';
import {compiler,fixture} from './fixture.mjs';
const sha=b=>createHash('sha256').update(b).digest('hex');
const named=process.argv[2]==='--ram-uart-pc-v1';
if(process.argv.length!==(named?3:2))throw Error('optional argument: --ram-uart-pc-v1');
const probe=named?fixture('board'):null;
const f=fixture('device-traffic'),sample=randomBytes(2);
const ram=Buffer.from(f.ram);ram.set([sample[0],0x24,0,0x36],0x20017);
const worker=`import {openMachine} from '/machine.mjs';
const hash=async b=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',b)),x=>x.toString(16).padStart(2,'0')).join('');
const ready=(async()=>{const image=await(await fetch('/compiler.wasm')).arrayBuffer();return [image,await openMachine(image)];})();let machine;
self.onmessage=async({data:p})=>{try{
  const [image,make]=await ready;let out;
  if(p[0]==='create'){const ram=new Uint8Array(await(await fetch('/seed')).arrayBuffer());machine=make({ram,frames:256,physicalBits:39,entry:65536n,...(p[1]?{profile:p[1]}:{serial:true}),pageSource:{first:32,count:1}});out=[self.constructor.name,await hash(image)];}
  else if(p[0]==='run')out=await machine.run();
  else if(p[0]==='credit')out=machine.devices.receiveCredit();
  else if(p[0]==='retire')out=machine.devices.retire();
  else if(p[0]==='reply')out=machine.devices.reply(p[1],p[2]);
  else if(p[0]==='bx')out=machine.readGpr(3);
  else if(p[0]==='missing'){
    const [name,entry,arg]=p.slice(1),ram=new Uint8Array(await(await fetch('/probe')).arrayBuffer());
    const m=make({profile:name,ram,frames:256,physicalBits:39,entry,bootArgument:arg}),r=await m.run();
    out=[m.profile.name,m.profile.portOwner(0x3f8),m.profile.portOwner(0x1f7),r.status,r.ip.toString(16),!!r.request,m.physical8(0x18000n)];
  }
  else throw Error('unknown witness operation');
  postMessage({value:out});
}catch(e){postMessage({error:String(e)});}};`;
const routes=new Map([['/',['text/html','<!doctype html><title>Serial wire witness</title>']],
 ['/worker.mjs',['text/javascript',worker]],['/seed',['application/octet-stream',ram.subarray(0,0x20000)]],
 ['/machine.mjs',['text/javascript',readFileSync(new URL('../../../src/machine/cpu/index.mjs',import.meta.url))]],
 ['/compiler.wasm',['application/wasm',compiler]]]);
if(probe)routes.set('/probe',['application/octet-stream',probe.ram]);
const dir=mkdtempSync(join(tmpdir(),'sods-uart-'));let browser,server;
try{
  const file=join(dir,'ram');writeFileSync(file,ram);
  const [end,bx,wire]=execFileSync(process.env.KVM_UART,[file,'10000',sample[1].toString(16)],{encoding:'utf8',timeout:2500,killSignal:'SIGKILL'}).trim().split(' ');
  server=createServer((req,res)=>{const r=routes.get(req.url);if(!r){res.writeHead(404).end();return;}res.writeHead(200,{'content-type':r[0],'cache-control':'no-store'});res.end(r[1]);});
  server.listen(0,'127.0.0.1');await once(server,'listening');
  if(!process.env.CHROMIUM_EXECUTABLE)throw Error('actual Chromium executable required');
  browser=await chromium.launch({executablePath:process.env.CHROMIUM_EXECUTABLE,headless:true});
  const page=await browser.newPage();await page.goto('http://127.0.0.1:'+server.address().port);
  const r=await page.evaluate(async([a,b,name,probes])=>{
    const w=new Worker('/worker.mjs',{type:'module'});
    const call=(...data)=>new Promise((ok,no)=>{const t=setTimeout(()=>no(Error('actual Worker did not reply: '+data[0])),5000);
      w.onerror=e=>{clearTimeout(t);no(Error(e.message));};w.onmessage=e=>{clearTimeout(t);e.data.error?no(Error(e.data.error)):ok(e.data.value);};w.postMessage(data);});
    try{
      const identity=await call('create',name),old=(await call('run')).request,oldRx=await call('credit'),retired=await call('retire');
      const oldRun=await call('run');await call('create',name);const first=(await call('run')).request;
      const media=new Uint8Array(4096);media.set([a,0x24,0,0x36],23);
      const oldPage=await call('reply',old,media),replayedRx=await call('reply',oldRx,b),filled=await call('reply',first,media);
      const one=(await call('run')).request,credit=await call('credit'),fed=await call('reply',credit,b);
      const sent=await call('reply',one,true),two=(await call('run')).request,repeat=await call('reply',one,true),sent2=await call('reply',two,true);
      const last=await call('run');
      const missing=[];for(const [entry,arg] of probes)missing.push(await call('missing',name,entry,arg));
      return {missing,identity,retired,oldStatus:oldRun.status,ownersDiffer:old.owner!==first.owner,oldPage,replayedRx,filled,fed,sent,repeat,sent2,
        status:last.status,end:last.ip.toString(16),bx:(await call('bx')).toString(16),wire:[one.byte,two.byte]};
    }finally{w.terminate();}
  },[...sample,named?'ram-uart-pc-v1':null,probe?[[probe.syms.boot_read,0x1f7],[probe.syms.data_write,0xfebf0000]]:[]]);
  const missing=probe?[['unsupported',probe.syms.read_port],['bus',probe.syms.write_phys]].map(([s,ip])=>['ram-uart-pc-v1','com1',null,s,ip.toString(16),false,0]):[];
  assert.deepEqual(r,{missing,identity:['DedicatedWorkerGlobalScope',sha(compiler)],retired:true,oldStatus:'retired',ownersDiffer:true,oldPage:false,
    replayedRx:false,filled:true,fed:true,sent:true,repeat:false,sent2:true,status:'halt',end,bx,wire:Array.from(Buffer.from(wire,'hex'))});
  assert.equal(wire,sample.toString('hex'));console.log(JSON.stringify({chrome:browser.version(),core:sha(compiler),x86:sha(ram),wire,...(probe?{missing:r.missing}:{}),status:r.status,guestIP:end,guestBX:bx,oldPage:false,oldRx:false,duplicateTx:false}));
}finally{if(browser)await browser.close();if(server)server.close();rmSync(dir,{recursive:true,force:true});}
