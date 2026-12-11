// Witness for the optional bounded transport, not a guest or lifecycle emulator.
import {open,run} from '../../src/index.mjs';
import {writeTicket} from '../../src/write-ticket.mjs';

async function execute({compiler,elf,nonce},post) {
  const returned=[];
  try {
    const image=(await open(compiler))(elf);
    const status=await run(image,(fd,bytes)=>{
      const ticket=writeTicket();
      post({kind:'offer',fd,bytes:[...bytes],handle:ticket.buffer});
      const count=ticket.wait(); returned.push(count);
      return count;
    },{argv:['witness',nonce],env:[]});
    post({kind:'exit',status,returned});
  } catch (e) {
    // Acknowledgement from *outside* the actual run, after its stack unwound.
    post({kind:'error',name:e.name,returned});
  }
}
if (typeof DedicatedWorkerGlobalScope!=='undefined' && globalThis instanceof DedicatedWorkerGlobalScope) {
  onmessage=({data})=>navigator.locks.request(data.lock,async()=>{
    await execute(data,r=>postMessage(r));
    // Deliberately keep this independent browser-owned lock even after run
    // finishes. The observer regains it only when the Worker itself is retired.
    await new Promise(()=>{});
  });
} else {
  const {parentPort}=await import('node:worker_threads');
  parentPort.on('message',data=>execute(data,r=>parentPort.postMessage(r)));
}
