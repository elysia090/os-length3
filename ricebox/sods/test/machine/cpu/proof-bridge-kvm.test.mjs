import test from 'node:test';import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';import {join} from 'node:path';import {tmpdir} from 'node:os';
import {execFileSync} from 'node:child_process';import {measured} from './transition-bridge.mjs';
test('physical x86 self-modifying guest, private PTY and translated-Wasm projection agree',async()=>{
 const t=await measured(),d=mkdtempSync(join(tmpdir(),'sods-transition-'));
 try{
   const path=join(d,'physical');writeFileSync(path,t.f.ram);
   const [ip,bx,wire,count]=execFileSync(process.env.KVM_UART,[path,'10000','a7'],
      {encoding:'utf8',timeout:2500,killSignal:'SIGKILL'}).trim().split(' ');
   assert.equal(wire,t.wire.toString('hex'));assert.equal(ip,t.ip.toString(16));assert.equal(bx,t.bx.toString(16));assert.equal(count,'4');
 }finally{rmSync(d,{recursive:true,force:true});}
});

import {measuredPrefix} from './transition-bridge.mjs';
import {runHardware} from './hardware.mjs';
test('actual #PF frame and full RAM prefix agree with the translated REP projection',async()=>{
 const t=await measuredPrefix(),h=runHardware(t.f,t.f.syms.repeat_store,'halt',0x21ff1,20);
 assert.equal(h.data.readUInt32LE(0),14);assert.equal(h.data.readUInt32LE(4),2);
 assert.equal(h.data.readBigUInt64LE(8),t.ip);assert.equal(h.data.readBigUInt64LE(32),BigInt(t.remaining));
 assert.deepEqual(h.bytes,t.observed);
});
