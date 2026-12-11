// Executed as an ordinary offline npm consumer. Nothing imports the checkout,
// the previous prototype, a private Rust export, or a test-owned output sink.
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {Worker,isMainThread,parentPort,workerData} from 'node:worker_threads';
import {once} from 'node:events';
import {open,run} from 'sods';
import {createOutputInbox,startAcknowledgedOutput} from 'sods/acknowledged-output';

const snapshot=s=>{const {pc,rax,retired,units}=s.status();return {pc,rax,retired,units};};
async function step(s,budget) {
  for(let i=0;i<50;i++){
    const event=s.step(budget);
    if(event.kind==='need-code'){await event.resume();continue;}
    return event;
  }
  throw new Error('finite preparation bound');
}
async function exercise(compiler,elf,endpoint,mode,observe) {
  const image=(await open(compiler))(elf);
  const session=await startAcknowledgedOutput(image,endpoint,{argv:['installed'],env:[]});
  const grant=20;
  assert.equal((await step(session,0)).kind,'budget');
  const initial=await step(session,grant);
  assert.equal(initial.kind,'write');
  assert.equal(initial.phase,'prepared');
  assert.equal(initial.issued,0n);
  if(mode==='resume') {
    const before=snapshot(session);
    await observe('prepared-unsent',[]);
    assert.equal(session.abort(initial.handle),true);
    assert.deepEqual(snapshot(session),before);
    const fresh=await step(session,grant);
    assert.equal(fresh.kind,'write');
    assert.equal(fresh.reservation,initial.reservation+1n);
    assert.equal(fresh.sequence,1n);
    assert.equal(session.abort(initial.handle),false);
    assert.equal(session.issue(initial.handle),null);
    const job=session.issue(fresh.handle);
    assert(job);
    assert.equal(session.status().phase,'unknown');
    assert.equal(session.abort(fresh.handle),false);
    assert.throws(()=>session.close(),/unresolved/);
    assert.deepEqual(await job.query(),{kind:'not-recorded'});
    await observe('issued-no-record',[]);
    assert.deepEqual(snapshot(session),before);

    // Let the actual receiver accept output. Do not deliver its reply to the
    // guest until after a real host checkpoint and explicit same-peer query.
    const delayed=await job.submit();
    assert.equal(delayed.kind,'committed');
    await observe('committed-awaiting-guest',[3]);
    await new Promise(resolve=>setImmediate(resolve));
    assert.equal((await step(session,0)).kind,'write');
    assert.equal(session.status().phase,'unknown');
    assert.deepEqual(snapshot(session),before);
    assert.equal(session.publish(fresh.handle),false);
    const recovered=await job.query(), repeat=await job.submit();
    assert.equal(recovered.kind,'already-committed');
    assert.equal(repeat.kind,'already-committed');
    await observe('same-receipt-no-new-effect',[3]);
    assert.equal(recovered.acknowledge(),true);
    assert.equal(session.status().phase,'confirmed');
    assert.deepEqual(snapshot(session),before);
    assert.equal(delayed.acknowledge(),false);
    assert.equal(repeat.acknowledge(),false);
    assert.equal(session.publish(fresh.handle),true);
    assert.equal(session.publish(fresh.handle),false);
    assert.deepEqual(snapshot(session),{pc:before.pc+2n,rax:3n,retired:before.retired+1n,units:before.units+1n});
  }
  const counts=mode==='resume'?[3]:[];
  let event=mode==='resume'?await step(session,grant):initial;
  for(let i=0;i<30;i++){
    if(event.kind==='exit'){
      session.close();
      await observe('closed',counts);
      return {status:event.status,counts};
    }
    if(event.kind==='budget') {event=await step(session,grant);continue;}
    assert.equal(event.kind,'write');
    const before=snapshot(session);
    const operation=session.issue(event.handle);
    const answer=await operation.submit();
    assert.equal(answer.kind,'committed');
    assert.equal(answer.acknowledge(),true);
    assert.deepEqual(snapshot(session),before);
    assert.equal(session.publish(event.handle),true);
    const after=snapshot(session);
    assert.equal(after.retired,before.retired+1n);
    assert.equal(after.pc,before.pc+2n);
    counts.push(Number(after.rax));
    event=await step(session,grant);
  }
  assert.fail('guest did not finish');
}
const decoder=new TextDecoder();
const ordinaryCompiler = new URL(import.meta.resolve('sods/compiler.wasm'));
const featureCompiler = new URL(import.meta.resolve('sods/compiler-acknowledged.wasm'));

if (!isMainThread) {
  const observe=async(phase,counts)=>{
    const response=once(parentPort,'message');
    parentPort.postMessage({kind:'observation',phase,counts});
    assert.deepEqual((await response)[0],{kind:'continue',phase});
  };
  const result = await exercise(workerData.feature,workerData.elf,workerData.endpoint,'resume',observe);
  parentPort.postMessage({kind:'finished',result});
  parentPort.close();
} else {
  const elf=readFileSync(process.argv[2]);
  const feature=await WebAssembly.compile(readFileSync(featureCompiler));
  const legacy=await WebAssembly.compile(readFileSync(ordinaryCompiler));
  const image=(await open(legacy))(elf);
  const standard=[];
  assert.equal(await run(image,(fd,bytes)=>{assert.equal(fd,1);standard.push(Buffer.from(bytes));return bytes.length;}),37);
  const text=Buffer.concat(standard), textBytes=text.length;
  assert.equal(text.toString(),'installed ACK\n');
  let rejectedCalled=0;
  const optedImage=(await open(feature))(elf);
  await assert.rejects(startAcknowledgedOutput(optedImage,()=>{rejectedCalled++;}),/real output inbox endpoint/);
  assert.equal(rejectedCalled,0);
  const wrongBuild=createOutputInbox();
  try {await assert.rejects(startAcknowledgedOutput(image,wrongBuild.connect()),/compiler-acknowledged/);}
  finally {wrongBuild.close();}
  assert.deepEqual(wrongBuild.records(),[]);
  function reader(inbox,stageTrace) {
    return (phase,counts)=>{
      const sum=counts.reduce((a,b)=>a+b,0);
      assert.deepEqual(inbox.records(),counts.map((count,i)=>({sequence:BigInt(i+1),count})));
      assert.deepEqual(Buffer.from(inbox.read()),text.subarray(0,sum));
      stageTrace.push({phase,bytes:sum});
    };
  }
  const localInbox=createOutputInbox({maxAccepted:3}),mainStages=[];
  try {
    const main=await exercise(feature,elf,localInbox.connect(),'resume',reader(localInbox,mainStages));
    assert.deepEqual(main,{status:37,counts:[3,3,3,3,textBytes-12]});
    assert.equal(decoder.decode(localInbox.read()),text.toString());
  } finally {localInbox.close();}
  const zero=createOutputInbox({maxAccepted:0}),zeroStages=[];
  try {
    const result=await exercise(feature,elf,zero.connect(),'zero',reader(zero,zeroStages));
    assert.deepEqual(result,{status:73,counts:[0]});
  } finally {zero.close();}
  const full=createOutputInbox(),fullStages=[];
  try {
    const result=await exercise(feature,elf,full.connect(),'full',reader(full,fullStages));
    assert.deepEqual(result,{status:37,counts:[textBytes]});
  } finally {full.close();}
  const workerInbox=createOutputInbox({maxAccepted:3}),workerStages=[];
  const endpoint=workerInbox.connect(),verify=reader(workerInbox,workerStages);
  let worker;
  try {
    worker=new Worker(new URL(import.meta.url),{workerData:{feature,elf,endpoint},transferList:[endpoint.port]});
    const exited=once(worker,'exit');
    const answer=await new Promise((resolve,reject)=>{
      worker.on('error',reject);
      worker.on('exit',status=>{if(status!==0)reject(new Error(`installed Worker exit ${status}`));});
      worker.on('message',event=>{
        try {
          if(event.kind==='observation'){
            verify(event.phase,event.counts);
            worker.postMessage({kind:'continue',phase:event.phase});
          } else if(event.kind==='finished')resolve(event.result);
          else reject(new Error('unrecognized installed Worker witness'));
        } catch(error) {reject(error);}
      });
    });
    assert.deepEqual(answer,{status:37,counts:[3,3,3,3,textBytes-12]});
    assert.equal((await exited)[0],0);
    assert.equal(decoder.decode(workerInbox.read()),text.toString());
  } finally {await worker?.terminate();workerInbox.close();}
  console.log(JSON.stringify({text:text.toString(),mainStages,workerStages,zeroStages,fullStages,
    callbackRejectedBeforeOffer:rejectedCalled===0,status:37,zeroStatus:73}));
}
