import test from 'node:test';import assert from 'node:assert/strict';
import {measured,measuredPrefix} from './transition-bridge.mjs';
test('warm actual CPU preserves ordered COM1 offers across a disjoint and a real guest code write',async()=>{
 const t=await measured();assert.equal(t.wire.toString('hex'),'3173');assert.deepEqual(t.holds,[0,0]);
});
test('a following fault preserves the completed REP prefix and restart PC',async()=>{
 assert.equal((await measuredPrefix()).projection,'rep:3:6:same:fault');
});
