// Compare the actual public compiler's run(frame, budget) with an x86 scalar
// oracle. For huge budgets, skip to the last lap with binary addition; do not
// ask an iterative test oracle to perform billions of unobservable steps.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {instructions} from './shape.mjs';

import {step as scalar,max,sign,mask} from './counted-reference.mjs';
const frame=64, cpu=256;
const fixtures={add1:[0,1,1n],substep:[0,1,-1n],zero:[0,1,0n],
                min:[12,10,-2147483648n],max:[12,10,2147483647n],inc:[11,3,1n]};
function addByDoubling(x,step,count) {
  for(let n=BigInt(count), w=mask(step);n;n>>=1n,w=mask(w+w)) if(n&1n)x=mask(x+w);
  return x;
}
function expected(x,n,f,start,first,step,inc,budget) {
  const s={x,n,f,pc:start,last:start-19n,used:0}, end=start+first+5n;
  if(budget>1000) {
    const limit=n||1n<<64n,available=BigInt(Math.floor(budget/3));
    const take=Number(available<limit?available:limit);
    if(take>1) {
      s.x=addByDoubling(x,step,take-1);s.n=mask(n-BigInt(take-1));
      s.used=(take-1)*3;s.last=end-2n;
      // For INC the only incoming arithmetic flag read is CF; for ADD none.
    }
  }
  while(s.used<budget&&s.pc!==end)scalar(s,start,first,step,inc);
  return s;
}
const leb=n=>{const a=[]; do {const next=Math.floor(n/128);a.push((n%128)|(next?128:0));n=next;}while(n);return a;};
// Mark one visit to the closed-form entry in a separate copy of the generated
// code, without changing its existing stack operands. Offset zero belongs only
// to this test's meter. The uninstrumented module is tested independently.
function meter(bytes,at) {
  let p=8;const u=()=>{let n=0,m=1,b;do{b=bytes[p++];n+=(b&127)*m;m*=128;}while(b&128);return n;};
  while(p<bytes.length) {
    const start=p,id=bytes[p++],len=u(),end=p+len;
    if(id!==10){p=end;continue;}
    assert.equal(u(),1);const size=u();assert.equal(p+size,end);
    const count=[0x41,0,0x41,0,0x28,2,0,0x41,1,0x6a,0x36,2,0];
    const body=[...bytes.subarray(p,at),...count,...bytes.subarray(at,end)];
    const payload=[1,...leb(body.length),...body];
    return Uint8Array.from([...bytes.subarray(0,start),10,...leb(payload.length),...payload,...bytes.subarray(end)]);
  }
  assert.fail('missing code section');
}
function harness(bytes) {
  const memory=new WebAssembly.Memory({initial:1,maximum:1}), module=new WebAssembly.Module(bytes);
  const run=new WebAssembly.Instance(module,{engine:{memory}}).exports.run;
  return {run,bytes:new Uint8Array(memory.buffer),view:new DataView(memory.buffer)};
}
const rows=readFileSync(0,'utf8').trim().split('\n');assert.equal(rows.length,10);
let same=0, traced=0, huge=0, refused=0;
for(const row of rows) {
  const [name,x86,wasm]=row.split(' '), raw=Buffer.from(wasm,'hex'), first=BigInt(x86.length/2-5);
  const div=instructions(raw).operations.filter(i=>i.op===0x6e);
  if(!fixtures[name]) {assert.equal(div.length,0,name);refused++;continue;}
  assert.equal(div.length,1,name);const a=harness(raw), m=harness(meter(raw,div[0].offset));
  const [rx,rn,step]=fixtures[name], inc=name==='inc';
  for(const base of [0x400000n,0x555578001000n])
  for(const [x,n] of [[0n,0n],[max,1n],[sign-1n,2n],[17n,5n],[0n,max],[max-3n,sign]])
  for(const f of [0x202n,0xad7n,0x303n])
  for(const budget of [0,1,2,3,4,5,6,7,8,9,13,15,16,35,...(f&256n?[]:[4294967294,4294967295])]) {
    const s=expected(x,n,f,base,first,step,inc,budget);
    let results=[];
    for(const h of [a,m]) {
      h.bytes.fill(0x59);h.view.setUint32(0,0,true);h.view.setUint32(frame,cpu,true);
      const put=(off,val)=>h.view.setBigUint64(off,val,true);
      put(cpu+8*rx,x);put(cpu+8*rn,n);put(cpu+128,base);put(cpu+136,f);put(frame+16,base-19n);
      const want=Buffer.from(h.bytes);const set=(off,val)=>want.writeBigUInt64LE(val,off);
      set(cpu+8*rx,s.x);set(cpu+8*rn,s.n);set(cpu+128,s.pc);set(cpu+136,s.f);set(frame+16,s.last);
      if(h===m&&budget>=3&&!(f&256n))want.writeUInt32LE(1,0);
      const retired=h.run(frame,budget)>>>0;
      assert.equal(retired,s.used,name+' retired '+budget);
      assert.equal(Buffer.compare(h.bytes,want),0,name+' state, PC, LAST, memory or grant '+[x,n,f,base,budget]);
      results.push(retired);
    }
    same++;if(f&256n)traced++;if(budget>1000)huge++;
  }
}
console.log('counted: '+same+' V8 whole-memory prefix pairs; '+traced+' traced; '+huge+' max-u32 grants; '+refused+' rejected shapes.');

