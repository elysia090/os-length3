// Supplement to the unchanged replay: Stop after one genuinely accepted prefix.
import {writeTicket} from '../../src/write-ticket.mjs';
const assert=(value,message)=>{if(!value)throw Error(message);};
const equal=(a,b,message)=>assert(JSON.stringify(a)===JSON.stringify(b),message);
const bytes=s=>[...new TextEncoder().encode(s)];
function start(worker,input) {
  const events=[],queue=[],tickets=[];let pending,stopping;
  const node=typeof worker.on==='function';
  const exited=node?new Promise(resolve=>worker.once('exit',resolve)):null;
  function deliver(event){
    events.push(event);
    if(event.kind==='offer')tickets.push(writeTicket(event.handle));
    if(pending){const done=pending;pending=null;done(event);}else queue.push(event);
  }
  if(node){worker.on('message',deliver);worker.on('error',e=>deliver({kind:'worker-error',name:e.name}));}
  else{worker.onmessage=e=>deliver(e.data);worker.onerror=e=>deliver({kind:'worker-error',name:e.message});}
  worker.postMessage(input);
  return {events,lock:input.lock,
    next(){return queue.length?Promise.resolve(queue.shift()):new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{pending=null;reject(Error('partial transport message deadline'));},4000);
      pending=value=>{clearTimeout(timer);resolve(value);};
    });},
    stop(){return stopping??=(async()=>{
      for(const ticket of tickets)ticket.cancel();
      worker.terminate();
      if(node)await exited;
      else await navigator.locks.request(input.lock,{signal:AbortSignal.timeout(4000)},()=>{});
    })();}
  };
}
async function offer(owner,fd,want) {
  const value=await owner.next();assert(value.kind==='offer'&&value.fd===fd,'actual output offer');
  equal(value.bytes,want,'guest produced exact remaining bytes');
  const view=new BigInt64Array(value.handle),end=performance.now()+3000;
  while(!Atomics.notify(view,0,1)){
    assert(performance.now()<end,'real synchronous import did not wait');
    await new Promise(resolve=>setTimeout(resolve,1));
  }
  return {bytes:value.bytes,ticket:writeTicket(value.handle)};
}
function accept(current,count,sink,fd) {
  // The sink commits the offered prefix, and only then returns its real count.
  sink.push([fd,current.bytes.slice(0,count)]);
  assert(current.ticket.reply(count),'single physical output acknowledgement');
}
export async function exercisePartial(makeWorker,compiler,elf,oldNonce,freshNonce) {
  assert(oldNonce!==freshNonce&&[oldNonce,freshNonce].every(n=>/^[a-f0-9]{16}$/.test(n)),'fresh owners');
  const owners=[],oldSink=[],freshSink=[];
  const launch=nonce=>{const owner=start(makeWorker(),{compiler,elf,nonce,lock:'sods-partial-'+nonce});owners.push(owner);return owner;};
  try {
    const old=launch(oldNonce),first=await offer(old,1,bytes(oldNonce));
    accept(first,5,oldSink,1);
    const tail=await offer(old,1,bytes(oldNonce.slice(5)));
    if(typeof document!=='undefined')assert(!await navigator.locks.request(old.lock,{ifAvailable:true},lock=>!!lock),'old lifetime lock held');
    assert(tail.ticket.cancel()&&!tail.ticket.cancel(),'pending suffix cancelled once');
    equal(await old.next(),{kind:'error',name:'AbortError',returned:[5]},'actual guest unwound after committed prefix');
    await old.stop();
    const fresh=launch(freshNonce),freshFirst=await offer(fresh,1,bytes(freshNonce));
    const lateAccepted=tail.ticket.reply(11);
    const staleWaiters=Atomics.notify(new BigInt64Array(tail.ticket.buffer),0);
    assert(!lateAccepted&&staleWaiters===0,'late reply cannot settle a retired suffix');
    accept(freshFirst,5,freshSink,1);
    accept(await offer(fresh,1,bytes(freshNonce.slice(5))),11,freshSink,1);
    accept(await offer(fresh,2,[69,0,255]),3,freshSink,2);
    const end=await fresh.next();equal(end,{kind:'exit',status:37,returned:[5,11,3]},'fresh guest completed independently');
    equal(old.events.map(e=>e.kind),['offer','offer','error'],'retired owner emitted no tail, stderr, or exit');
    equal(oldSink,[[1,bytes(oldNonce.slice(0,5))]],'only five old bytes committed');
    equal(freshSink,[[1,bytes(freshNonce.slice(0,5))],[1,bytes(freshNonce.slice(5))],[2,[69,0,255]]],'fresh sink bytes');
    return {oldReturned:[5],oldAcceptedBytes:5,oldEvents:['offer','offer','error'],lateAccepted,staleWaiters,fresh:37,accepted:end.returned};
  }finally{await Promise.all(owners.map(owner=>owner.stop()));}
}
