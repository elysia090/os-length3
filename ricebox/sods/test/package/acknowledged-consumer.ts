// This fixture runs only against the installed archive and its real output inbox.
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
import {MessagePort,Worker,isMainThread,parentPort,workerData} from 'node:worker_threads';
import {once} from 'node:events';
import {open,run} from 'sods';
import {
  createOutputInbox, startAcknowledgedOutput,
  type AcknowledgedSession, type OutputEndpoint, type OutputInbox,
} from 'sods/acknowledged-output';

type Stage = {phase: string; bytes: number};
type Observe = (phase: string, counts: readonly number[]) => void | Promise<void>;
type WorkerInput = {feature: WebAssembly.Module; elf: Uint8Array; endpoint: OutputEndpoint};
type ExerciseResult = {status: number; counts: number[]};
type WorkerEvent =
  | {kind: 'observation'; phase: string; counts: number[]}
  | {kind: 'finished'; result: ExerciseResult};

const snapshot=(s: AcknowledgedSession)=>{const {pc,rax,retired,units}=s.status();return {pc,rax,retired,units};};
async function step(s: AcknowledgedSession, budget: number) {
  for(let i=0;i<50;i++){
    const event=s.step(budget);
    if(event.kind==='need-code'){await event.resume();continue;}
    return event;
  }
  throw new Error('finite preparation bound');
}
async function exercise(
  compiler: WebAssembly.Module, elf: Uint8Array, endpoint: OutputEndpoint,
  mode: 'resume' | 'zero' | 'full', observe: Observe,
): Promise<ExerciseResult> {
  const image=(await open(compiler))(elf);
  const session=await startAcknowledgedOutput(image,endpoint,{argv:['installed'],env:[]});
  const grant=20;
  assert.equal((await step(session,0)).kind,'budget');
  const initial=await step(session,grant);
  assert(initial.kind === 'write');
  assert.equal(initial.phase,'prepared');
  assert.equal(initial.issued,0n);
  if(mode==='resume') {
    const before=snapshot(session);
    await observe('prepared-unsent',[]);
    assert.equal(session.abort(initial.handle),true);
    assert.deepEqual(snapshot(session),before);
    const fresh=await step(session,grant);
    assert(fresh.kind === 'write');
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
    assert(delayed.kind === 'committed');
    await observe('committed-awaiting-guest',[3]);
    await new Promise(resolve=>setImmediate(() => resolve(undefined)));
    assert.equal((await step(session,0)).kind,'write');
    assert.equal(session.status().phase,'unknown');
    assert.deepEqual(snapshot(session),before);
    assert.equal(session.publish(fresh.handle),false);
    const recovered=await job.query(), repeat=await job.submit();
    assert(recovered.kind === 'already-committed');
    assert(repeat.kind === 'already-committed');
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
    assert(event.kind === 'write');
    const before=snapshot(session);
    const operation=session.issue(event.handle);
    assert(operation);
    const answer=await operation.submit();
    assert(answer.kind === 'committed');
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
  const channel = parentPort;
  assert(channel);
  const observe: Observe = async (phase, counts) => {
    const response = once(channel, 'message');
    channel.postMessage({kind: 'observation', phase, counts});
    assert.deepEqual((await response)[0], {kind: 'continue', phase});
  };
  const {feature, elf, endpoint} = workerData as WorkerInput;
  const result = await exercise(feature, elf, endpoint, 'resume', observe);
  channel.postMessage({kind: 'finished', result} satisfies WorkerEvent);
  channel.close();
} else {
  const file = process.argv[2];
  assert(file);
  const elf = readFileSync(file);
  const feature=await WebAssembly.compile(readFileSync(featureCompiler));
  const ordinary=await WebAssembly.compile(readFileSync(ordinaryCompiler));
  const image=(await open(ordinary))(elf);
  const standard: Buffer[] = [];
  assert.equal(await run(image,(fd,bytes)=>{assert.equal(fd,1);standard.push(Buffer.from(bytes));return bytes.length;}),37);
  const text=Buffer.concat(standard), textBytes=text.length;
  assert.equal(text.toString(),'installed ACK\n');
  let rejectedCalled=0;
  const optedImage=(await open(feature))(elf);
  const callback = () => { rejectedCalled++; };
  // A plain callback is intentionally not an output inbox endpoint.
  await assert.rejects(startAcknowledgedOutput(optedImage, callback as unknown as OutputEndpoint),
    /real output inbox endpoint/);
  assert.equal(rejectedCalled,0);
  const wrongBuild=createOutputInbox();
  try {await assert.rejects(startAcknowledgedOutput(image,wrongBuild.connect()),/compiler-acknowledged/);}
  finally {wrongBuild.close();}
  assert.deepEqual(wrongBuild.records(),[]);
  function reader(inbox: OutputInbox, stageTrace: Stage[]): Observe {
    return (phase,counts)=>{
      const sum=counts.reduce((a,b)=>a+b,0);
      assert.deepEqual(inbox.records(),counts.map((count,i)=>({sequence:BigInt(i+1),count})));
      assert.deepEqual(Buffer.from(inbox.read()),text.subarray(0,sum));
      stageTrace.push({phase,bytes:sum});
    };
  }
  const localInbox=createOutputInbox({maxAccepted:3});
  const mainStages: Stage[] = [];
  try {
    const main=await exercise(feature,elf,localInbox.connect(),'resume',reader(localInbox,mainStages));
    assert.deepEqual(main,{status:37,counts:[3,3,3,3,textBytes-12]});
    assert.equal(decoder.decode(localInbox.read()),text.toString());
  } finally {localInbox.close();}
  const zero=createOutputInbox({maxAccepted:0});
  const zeroStages: Stage[] = [];
  try {
    const result=await exercise(feature,elf,zero.connect(),'zero',reader(zero,zeroStages));
    assert.deepEqual(result,{status:73,counts:[0]});
  } finally {zero.close();}
  const full=createOutputInbox();
  const fullStages: Stage[] = [];
  try {
    const result=await exercise(feature,elf,full.connect(),'full',reader(full,fullStages));
    assert.deepEqual(result,{status:37,counts:[textBytes]});
  } finally {full.close();}
  const workerInbox=createOutputInbox({maxAccepted:3});
  const workerStages: Stage[] = [];
  const endpoint=workerInbox.connect(),verify=reader(workerInbox,workerStages);
  let worker: Worker | undefined;
  try {
    assert(endpoint.port instanceof MessagePort);
    const child = new Worker(new URL(import.meta.url), {
      workerData: {feature, elf, endpoint} satisfies WorkerInput, transferList: [endpoint.port],
    });
    worker = child;
    const exited = once(child, 'exit');
    const answer = await new Promise<ExerciseResult>((resolve, reject) => {
      child.on('error',reject);
      child.on('exit',status=>{if(status!==0)reject(new Error(`installed Worker exit ${status}`));});
      child.on('message',(event: WorkerEvent)=>{
        try {
          if(event.kind==='observation'){
            verify(event.phase,event.counts);
            child.postMessage({kind:'continue',phase:event.phase});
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
