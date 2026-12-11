import {writeTicket} from '../../src/write-ticket.mjs';
// A real partially accepted write must return to this exact guest; no test
// code generates its following offers, errno exit or success exit.
export const code=`mov 16(%rsp),%r12
  mov $16,%r13
write_more: mov $1,%eax;mov $1,%edi;mov %r12,%rsi;mov %r13,%rdx;syscall
  test %rax,%rax;js io_error;jz no_progress
  add %rax,%r12;sub %rax,%r13;jne write_more
  mov $1,%eax;mov $2,%edi;lea marker(%rip),%rsi;mov $3,%edx;syscall
  cmp $3,%rax;jne bad;mov $37,%edi;jmp finish
io_error: cmp $-5,%rax;jne bad;mov $71,%edi;jmp finish
no_progress: mov $72,%edi;jmp finish
bad: mov $99,%edi
finish: mov $60,%eax;syscall;ud2
.section .rodata
marker: .byte 69,0,255`;
function check(value,label){if(!value)throw Error(label);}
function equal(a,b,label){check(JSON.stringify(a)===JSON.stringify(b),label);}
const bytes=s=>[...new TextEncoder().encode(s)];
function owner(worker,input) {
  const all=[],queue=[],handles=[];
  let pending,stopping;
  function deliver(value){
    all.push(value);
    if(value.kind==='offer')handles.push(writeTicket(value.handle));
    if(pending){const take=pending;pending=null;take(value);}
    else queue.push(value);
  }
  const node=typeof worker.on==='function';
  const exited=node ? new Promise(resolve=>worker.once('exit',resolve)) : null;
  if(node){worker.on('message',deliver);worker.on('error',e=>deliver({kind:'worker-error',name:e.name}));}
  else{worker.onmessage=e=>deliver(e.data);worker.onerror=e=>deliver({kind:'worker-error',name:e.message});}
  worker.postMessage(input);
  return {
    all,lock:input.lock,
    next:()=>queue.length ? Promise.resolve(queue.shift()) : new Promise((resolve,reject)=>{
      const timer=setTimeout(()=>{pending=null;reject(Error('worker message deadline'));},4000);
      pending=v=>{clearTimeout(timer);resolve(v);};
    }),
    stop(){
      if(!stopping)stopping=(async()=>{
        for(const handle of handles)handle.cancel(); // also unstick a failed witness
        worker.terminate();
        if(node){await exited; return;}
        await navigator.locks.request(input.lock,{signal:AbortSignal.timeout(4000)},()=>{});
      })();
      return stopping;
    }
  };
}
async function blocked(endpoint,fd,data) {
  const offer=await endpoint.next();
  check(offer.kind==='offer' && offer.fd===fd,'wrong physical offer');
  equal(offer.bytes,data,'wrong bytes');
  const view=new BigInt64Array(offer.handle),end=performance.now()+3000;
  // A bare notify (no reply) proves the real, synchronous import is waiting.
  while(!Atomics.notify(view,0,1)){
    if(performance.now()>=end)throw Error('transport never blocked');
    await new Promise(r=>setTimeout(r,1));
  }
  return writeTicket(offer.handle);
}
export async function exercise(makeWorker,compiler,elf,oldNonce,freshNonce) {
  check(oldNonce!==freshNonce && [oldNonce,freshNonce].every(n=>/^[a-f0-9]{16}$/.test(n)),'fresh input');
  const owners=[];
  function start(nonce){
    const e=owner(makeWorker(),{compiler,elf,nonce,lock:'sods-'+nonce+'-'+owners.length});
    owners.push(e);return e;
  }
  try{
    const old=start(oldNonce),late=await blocked(old,1,bytes(oldNonce));
    if(typeof document!=='undefined'){
      const free=await navigator.locks.request(old.lock,{ifAvailable:true},lock=>!!lock);
      check(!free,'old Worker never held its lifetime lock');
    }
    check(late.cancel() && !late.cancel(),'stop is not a single terminal transition');
    const retired=await old.next();
    equal(retired,{kind:'error',name:'AbortError',returned:[]},'guest did not unwind after stop');
    await old.stop(); // Node exit event or physical release of browser Worker lock

    const fresh=start(freshNonce),first=await blocked(fresh,1,bytes(freshNonce));
    const lateAccepted=late.reply(16); // deliver to original handle, no test generation filter
    const staleWaiters=Atomics.notify(new BigInt64Array(late.buffer),0);
    check(!lateAccepted && staleWaiters===0,'retired request accepted a late response');
    check(first.reply(5) && !first.cancel() && !first.reply(5),'completion did not win exactly once');
    const tail=await blocked(fresh,1,bytes(freshNonce.slice(5)));check(tail.reply(11),'tail rejected');
    const stderr=await blocked(fresh,2,[69,0,255]);check(stderr.reply(3),'stderr rejected');
    const end=await fresh.next();
    equal(end,{kind:'exit',status:37,returned:[5,11,3]},'new owner lost or duplicated progress');
    equal(old.all.map(e=>e.kind),['offer','error'],'event from retired guest');
    const observed=[];
    for(const [n,outcome] of [[17,{kind:'error',name:'RangeError'}],[-5,{kind:'exit',status:71}],[0,{kind:'exit',status:72}]]){
      const e=start(freshNonce),t=await blocked(e,1,bytes(freshNonce));check(t.reply(n),'first settlement lost');
      const {returned,...actual}=await e.next();
      equal(actual,outcome,'transport did not reach expected public run outcome');
      equal(returned,[n],'unexpected transport return');observed.push(actual);
    }
    return {freshNonce,accepted:end.returned,fresh:end.status,retiredReturned:retired.returned.length,
      staleWaiters,lateAccepted,observed};
  }finally{await Promise.all(owners.map(e=>e.stop()));}
}
