// Only installed public entry points execute the guest. This file is copied
// beside a fresh offline consumer; the checkout is not on its module path.
import {readFileSync} from 'node:fs';
import {once} from 'node:events';
import {Worker,isMainThread,parentPort,workerData} from 'node:worker_threads';
import {open,run} from 'sods';
import {writeTicket} from 'sods/write-ticket';
const ticket=writeTicket(),peer=writeTicket(ticket.buffer);
if(!peer.reply(3)||ticket.wait()!==3||ticket.cancel())throw new Error('installed output ticket');
import {openUserspace,startUserspace} from 'sods/userspace';
import {installedMapped} from './installed-mapped.mjs';
const file=isMainThread?process.argv[2]:workerData.file;
const compiler=readFileSync(new URL(import.meta.resolve('sods/compiler.wasm')));
const compilerModule=isMainThread?await WebAssembly.compile(compiler):workerData.compiler;
const elf=readFileSync(file);
const want=(status,streams)=>({status,stdout:Buffer.concat(streams[0]).toString('hex'),stderr:Buffer.concat(streams[1]).toString('hex')});
const owned=(await open(compilerModule))(elf),streams=[[],[]];
const status=await run(owned,(fd,bytes)=>{streams[fd-1].push(Buffer.from(bytes));return bytes.length;},{argv:['guest']});
const image=want(status,streams);
const user=(await openUserspace(compilerModule))(elf),external=[[],[]];
let stop=await startUserspace(user,{argv:['guest']});
for(let n=0;n<1000&&stop.kind!=='exit';n++) {
  if(stop.kind==='need-code'){stop=await stop.resume();continue;}
  const [fd,at,length]=stop.args;
  if(stop.number===60n)stop=stop.exit(Number(fd&255n));
  else if(stop.number===1n&&(fd===1n||fd===2n)) {
    external[Number(fd)-1].push(Buffer.from(stop.memory.copyIn(at,Number(length))));stop=stop.resume(length);
  } else throw new Error('unexpected installed guest syscall');
}
if(stop.kind!=='exit')throw new Error('installed execution limit');
const result={image,external:want(stop.status,external),
  mappedBytes:await installedMapped(compiler,elf),mappedModule:await installedMapped(compilerModule,elf)};
if(isMainThread) {
  const worker=new Worker(new URL(import.meta.url),{workerData:{file,compiler:compilerModule}});
  const ended=once(worker,'exit'),[remote]=await once(worker,'message');
  if((await ended)[0]!==0)throw new Error('installed Worker failed');
  console.log(JSON.stringify([result,remote]));
} else parentPort.postMessage(result);
