// Run directly, not through a filterable test discovery process.
import assert from 'node:assert/strict';import {readFileSync} from 'node:fs';
import {measured,measuredPrefix} from './transition-bridge.mjs';
const trace=await measured(),rep=await measuredPrefix();
assert.deepEqual([trace.events,rep.projection],readFileSync(process.argv[2],'utf8').trimEnd().split('\n'));
console.log(JSON.stringify({wire:trace.wire.toString('hex'),events:trace.events,heldUnits:trace.holds,
  emissionsAndLinksAtSamePC:trace.valueVisits,invalidated:String(trace.drops),rep:rep.projection}));
