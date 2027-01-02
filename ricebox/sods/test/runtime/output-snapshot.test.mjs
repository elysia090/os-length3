import test from 'node:test';
import assert from 'node:assert/strict';
import {residentExports} from '../../src/engine.mjs';

// Real typed Wasm import, re-exported as offer(fd, u32 start, u32 count).
// This tests the SDK at raw linear-memory boundaries, with no Rust fixture.
const bridge=new WebAssembly.Module(Uint8Array.of(
  0,97,115,109,1,0,0,0,1,8,1,96,3,127,127,127,1,127,
  2,12,1,2,105,111,5,119,114,105,116,101,0,0,5,4,1,1,1,4,
  7,18,2,6,109,101,109,111,114,121,2,0,5,111,102,102,101,114,0,0));
test('SDK result validation never coerces or reflects on host-owned values',()=>{
  let value,traps=0,calls=0,fd;
  const e=residentExports(bridge,(stream,b)=>{calls++;fd=stream;assert.deepEqual([...b],[5,6]);return value;});
  new Uint8Array(e.memory.buffer).set([5,6],2);
  const rev=Proxy.revocable({},{}); rev.revoke();
  const sideEffect=new Proxy({},{get(){traps++;throw Error('unexpected conversion');}});
  const never=[NaN,Infinity,-Infinity,1.5,'1',true,false,null,undefined,7n,Symbol('off'),
    Object(1),{valueOf(){traps++;return 1;}},sideEffect,rev.proxy,()=>1];
  const range=[-2147483649,2147483648,2147483647,3,Number.MAX_SAFE_INTEGER,-1e200];
  const allowed=[-2147483648,-38,-1,-0,0,1,2];
  for(value of never) assert.throws(()=>e.offer(-1,2,2),{constructor:TypeError,message:'byte-write result must be an integer'});
  for(value of range) assert.throws(()=>e.offer(-1,2,2),{constructor:RangeError,message:'byte-write result is outside the offered range'});
  for(value of allowed) assert.equal(e.offer(-1,2,2),value|0);
  assert.equal(traps,0);assert.equal(fd,0xffffffff);assert.equal(calls,never.length+range.length+allowed.length);
});
test('SDK never clamps raw bounds, keeps zero-at-end, snapshots before callbacks and refreshes on grow',()=>{
  let calls=0,grow=false,prev,held=[];
  const e=residentExports(bridge,(_fd,bytes)=>{
    const expected=prev;calls++;
    assert.deepEqual([...bytes],expected);assert.notEqual(bytes.buffer,e.memory.buffer);
    held.push(bytes);bytes.fill(0x3f);
    if(grow) { const old=e.memory.buffer; e.memory.grow(1);assert.equal(old.byteLength,0);grow=false; }
    return bytes.length;
  });
  let m=new Uint8Array(e.memory.buffer);
  m.set([2,4,7],65533);
  for(const [start,n] of [[65536,1],[65537,0],[-1,0],[-1,1],[65535,2],[3,-1]]) {
    const expected=(()=>{try{new Uint8Array(e.memory.buffer,start>>>0,n>>>0);}catch(err){return err.message;}})();
    assert.throws(()=>e.offer(1,start,n),{constructor:RangeError,message:expected});
  }
  assert.equal(calls,0);
  prev=[];e.offer(1,65536,0);
  prev=[7];e.offer(2,65535,1);
  assert.equal(m[65535],7);
  prev=[2,4,7];grow=true;e.offer(1,65533,3);assert.equal(m.byteLength,0);
  m=new Uint8Array(e.memory.buffer);m[65536]=81;prev=[81];e.offer(1,65536,1);
  assert.deepEqual([...m.slice(65533,65537)],[2,4,7,81]);
  assert.deepEqual(held.map(b=>[...b]),[[],[63],[63,63,63],[63]]);
});
test('RAB same buffer growth and replacement with a new fixed buffer',{skip:!WebAssembly.Memory.prototype.toResizableBuffer},()=>{
  const seen=[];const e=residentExports(bridge,(_f,b)=>{seen.push(b);return b.length;});
  const fixed=e.memory.buffer;
  new Uint8Array(fixed)[0]=23;e.offer(1,0,1);
  const rab=e.memory.toResizableBuffer();assert.equal(fixed.byteLength,0);
  e.offer(1,0,1);e.memory.grow(1);assert.equal(e.memory.buffer,rab);
  new Uint8Array(rab).set([53,54],65536);e.offer(1,65536,1);e.offer(1,65536,2);
  const again=e.memory.toFixedLengthBuffer();assert.equal(rab.byteLength,0);
  new Uint8Array(again)[65536]=99;e.offer(1,65536,1);
  assert.deepEqual(seen.map(b=>[...b]),[[23],[23],[53],[53,54],[99]]);
});
test('SDK byte-slice construction does not hand the whole-RAM view to a species hook',()=>{
  const e=residentExports(bridge,(_f,b)=>b.length);
  const original=Object.getOwnPropertyDescriptor(Uint8Array,Symbol.species);
  let calls=0;
  try {
    Object.defineProperty(Uint8Array,Symbol.species,{configurable:true,get(){calls++;return Uint8Array;}});
    assert.equal(e.offer(1,0,2),2);
  } finally {
    if(original) Object.defineProperty(Uint8Array,Symbol.species,original);
    else delete Uint8Array[Symbol.species];
  }
  assert.equal(calls,0);
});
