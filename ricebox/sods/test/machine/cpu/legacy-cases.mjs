// The same independently assembled ROM/RAM is used by the browser, Node,
// and the real KVM witness. The clock is advanced only at a guest boundary.
import assert from 'node:assert/strict';
import {args,data} from './fixture.mjs';
export const create=(make,f,arg=0)=>make({...args(f,arg),legacyClock:true});
export async function finish(m,budget,untilInterruptible=false){
  // Bound the witness by actual returned guest work, not a host sleep.
  for(let i=0;i<1200;i++){
    const r=await m.run({maxUnits:budget,untilInterruptible});
    if(r.status!=='budget')return r;
  }
  throw Error('guest did not reach its declared boundary');
}
export async function seek(m,ip){
  for(let i=0;i<200;i++){
    const r=await m.run({maxUnits:1});assert.equal(r.status,'budget');
    if(r.ip===ip)return r;
  }
  throw Error('guest did not reach its known input boundary');
}
export const cases32=[
  ['one-shot',0,'final_hlt'],['rep','rep_case','rep_final','rep','rep_site'],
  ['rep-before','rep_case','rep_final','wait-pit','rep_site'],['rep-after','rep_case','rep_final','wait-pit','rep_after'],
  ['pins','pins_case','pins_final','pins','pins_sleep'],
  ['periodic','periodic_case','periodic_final'],['mask','mask_case','mask_final','wait-pit','mask_probe'],
  ['shadow','shadow_case','shadow_final','wait-pit','shadow_probe'],
];
export const cases64=[['kernel64',1,'final_hlt'],['outer64',2,'final_hlt','wait-pit','user_site'],
  ['ist64',3,'final_hlt'],['allowed-port',5,'final_hlt']];
export const arg=(f,a)=>typeof a==='string'?f.syms[a]:a;
export async function scenario(make,f,c,budget){
  const [name,a,end]=c,m=create(make,f,arg(f,a));const clocks=[];
  const edge=(offset=0)=>{let d=m.clock().nextPitEdge;assert.ok(d>offset);m.advanceTicks(BigInt(d-offset));};
  const snap=()=>clocks.push(m.clock().ticks);
  if(name==='shadow'){await seek(m,f.syms.shadow_probe);snap();edge();}
  else if(['rep','rep-before','rep-after','mask','outer64'].includes(name)){
    const before=await finish(m,budget,true);
    assert.equal(before.status,'interrupt-window');assert.equal(before.ip,f.syms[name.startsWith('rep')?'rep_site':c[4]]);
    snap();edge(name==='rep'?7:name==='rep-after'?257:0);
  }else if(name==='pins'){
    const h=await finish(m,budget);assert.equal(h.status,'halt');assert.equal(h.ip,f.syms.pins_after);snap();
    for(const pin of [8,1]){m.setIrqLine(pin,true);m.setIrqLine(pin,false);}
  }else if(name!=='allowed-port'){
    const count=name==='periodic'?3:1;
    for(let i=0;i<count;i++){
      const h=await finish(m,budget);assert.equal(h.status,'halt');
      assert.equal(m.clock().delivered,BigInt(i));snap();edge();
    }
  }
  const r=await finish(m,budget);assert.equal(r.status,'halt');assert.equal(r.ip,f.syms[end]+1n);
  assert.equal(m.readGpr(3),73n);snap();
  return {data:data(m),r,m,clocks};
}
