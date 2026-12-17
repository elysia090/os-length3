import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readOnce} from './read-once.ts';

const module=new WebAssembly.Module(Uint8Array.of(0,97,115,109,1,0,0,0));
test('one-use delivery and notifications survive callback failure; close suppresses late results',async()=>{
  const image={module},calls:string[]=[],notifyFailure=new Error('observer');
  const pending:{resolve(value: typeof image|null):void; reject(err:Error):void}[]=[];
  const r=readOnce(k=>k==='ok',k=>new Promise<typeof image|null>((resolve,reject)=>{calls.push(k);pending.push({resolve,reject});}),
    ()=>{calls.push('ready');},()=>{calls.push('used');throw notifyFailure;});
  assert.equal(r.take('other'),null);
  assert.equal(r.take('ok'),undefined);assert.equal(r.take('ok'),undefined);assert.equal(r.reading(),1);
  await new Promise<void>(resolve=>setImmediate(resolve));assert.deepEqual(calls,['ok']);
  pending[0]!.resolve(image);await new Promise<void>(resolve=>setImmediate(resolve));
  assert.deepEqual(calls,['ok','used','ready']);assert.deepEqual(r.failures,[notifyFailure]);
  assert.equal(r.take('ok'),image);assert.equal(r.take('ok'),undefined); // next consume needs a new read
  await new Promise<void>(resolve=>setImmediate(resolve));r.close();
  assert.equal(r.reading(),1);pending[1]!.resolve(image);await new Promise<void>(resolve=>setImmediate(resolve));
  assert.equal(r.reading(),0);assert.equal(r.take('ok'),null);assert.deepEqual(calls,['ok','used','ready','ok']);
});
