// The test never reads the compiler's raw linear memory or treats an address
// in JS as a GPA: seed physical bytes, then use the normal machine ports.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {physicalImage,ramBytes} from './pages.mjs';
export const compiled=new WebAssembly.Module(readFileSync(process.env.MACHINE_MEMORY));
export function empty(){ return new WebAssembly.Instance(compiled).exports; }
export function fresh(bits=39){
  const m=empty();assert.equal(m.initPhysical(ramBytes/4096,bits),1);
  const {words,bytes}=physicalImage(bits);
  for(const [at,value] of words)assert.equal(m.putPhysical64(at,value),1);
  for(const [at,value] of bytes)assert.equal(m.putPhysical8(at,value),1);
  return m;
}
export const work=m=>[m.walkCount(),m.translationHits(),m.pageTableReads()].map(Number);
