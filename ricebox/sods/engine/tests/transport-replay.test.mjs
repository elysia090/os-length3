import test from 'node:test';
import assert from 'node:assert/strict';
import {Worker} from 'node:worker_threads';
import {spawnSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {assemble,guest,translator} from './native-oracle.mjs';
import {code,exercise} from './transport-replay.mjs';
test('Node Worker: real blocked Wasm write, stop before reply, fresh replay, short/error/oversize results',async()=>{
  const f=assemble(guest(code)),fresh=randomBytes(8).toString('hex'),old=randomBytes(8).toString('hex');
  const linux=spawnSync(f.file,[fresh],{env:{},timeout:1500});assert.ifError(linux.error);
  assert.equal(linux.status,37);assert.equal(linux.stdout.toString(),fresh);assert.deepEqual([...linux.stderr],[69,0,255]);
  const r=await exercise(()=>new Worker(new URL('./transport-port.mjs',import.meta.url)),translator,f.elf,old,fresh);
  assert.equal(r.fresh,linux.status);
});

import {writeTicket} from '../../src/write-ticket.mjs';

test('tickets spend exactly one eight-byte cell and never coerce or recycle a reply',()=>{
  for(const n of [-2147483648,-5,0,1,2147483647]){
    const ticket=writeTicket(),peer=writeTicket(ticket.buffer);
    assert.equal(ticket.buffer.byteLength,8);
    for(const bad of [2147483648,-2147483649,4294967297,1.5,NaN,Infinity,1n,undefined])
      assert.throws(()=>peer.reply(bad),RangeError);
    assert.equal(peer.reply(n),true);assert.equal(ticket.cancel(),false);
    assert.equal(ticket.reply(n),false);assert.equal(ticket.wait(),n);
  }
  assert.throws(()=>writeTicket(new ArrayBuffer(8)),TypeError);
  assert.throws(()=>writeTicket(new SharedArrayBuffer(16)),RangeError);
  if (Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype,'growable'))
    assert.throws(()=>writeTicket(new SharedArrayBuffer(8,{maxByteLength:16})),RangeError);
  const a=writeTicket(),b=writeTicket();
  assert.notEqual(a.buffer,b.buffer);
  assert.equal(a.cancel(),true);assert.equal(a.reply(1),false);
  assert.throws(()=>a.wait(),{name:'AbortError'});
  assert.equal(b.reply(1),true);assert.equal(b.wait(),1);
});

test('simultaneous physical responders publish exactly one terminal value',async()=>{
  const {once}=await import('node:events');
  const ticket=writeTicket(),start=new Int32Array(new SharedArrayBuffer(4));
  const code=`import {parentPort,workerData as d} from 'node:worker_threads';
    const {writeTicket}=await import(d.url),t=writeTicket(d.handle),s=new Int32Array(d.start);
    parentPort.postMessage('ready');while(!Atomics.load(s,0))Atomics.wait(s,0,0);
    parentPort.postMessage(d.choice==='reply'?t.reply(-5):t.cancel());`;
  const workers=['reply','cancel'].map(choice=>new Worker(new URL('data:text/javascript,'+encodeURIComponent(code)),
    {workerData:{choice,handle:ticket.buffer,start:start.buffer,url:new URL('../../src/write-ticket.mjs',import.meta.url).href}}));
  try{
    assert.deepEqual(await Promise.all(workers.map(w=>once(w,'message').then(([x])=>x))),['ready','ready']);
    const answers=Promise.all(workers.map(w=>once(w,'message').then(([x])=>x)));
    Atomics.store(start,0,1);Atomics.notify(start,0);
    const [replied,cancelled]=await answers;
    assert.equal(Number(replied)+Number(cancelled),1);
    if(replied)assert.equal(ticket.wait(),-5);else assert.throws(()=>ticket.wait(),{name:'AbortError'});
    assert.equal(ticket.cancel(),false);assert.equal(ticket.reply(42),false);
  }finally{await Promise.all(workers.map(w=>w.terminate()));}
});
