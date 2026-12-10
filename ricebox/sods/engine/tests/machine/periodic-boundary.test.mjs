// Actual optional Wasm against an eager per-instruction receipt oracle. The
// oracle advances and latches each due edge independently, never by a prefix rank.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';

const module = new WebAssembly.Module(readFileSync(process.env.MACHINE_WASM));
const BASE = 0x100;
const MAX = 0xffff_ffff_ffff_ffffn;
const STATUS = {budget:1, offer:2, fence:3, clock:4, stop:5, wait:6};
const enc = {
  nop:[0x90], inc:[0x40], add:[0x05,7,0,0,0], mov:[0xb8,0x44,0x33,0x22,0x11],
  sti:[0xfb], cli:[0xfa], hlt:[0xf4], ret:[0xc3], jump:[0xeb,0],
  store:[0xa3,0xf0,3,0,0],
};
const ordinary = new Set(['nop','inc','add','mov','sti','cli']);
function machine(actions, now) {
  const bytes=actions.flatMap(x=>enc[x]);
  const e=new WebAssembly.Instance(module).exports;
  assert.equal(e.initPhysical(Math.ceil((BASE+bytes.length)/4096),39),1);
  const p=e.seedRange(BigInt(BASE),bytes.length);assert.notEqual(p,0);
  new Uint8Array(e.memory.buffer,p,bytes.length).set(bytes);
  assert.equal(e.boot32(BigInt(BASE),37),1);
  assert.equal(e.bindUnitTable(e.__indirect_function_table.grow(e.unitCapacity())),1);
  assert.equal(e.irqBoundaryEnable(now),1);
  return e;
}
const get=(e,k)=>BigInt.asUintN(64,e.irqBoundaryField(k));
function observe(e){return {
  clock:get(e,0), issued:Number(get(e,1)), lastRetired:Number(get(e,2)),
  offers:get(e,3), phase:Number(get(e,4)), shadow:Boolean(get(e,5)),
  next:get(e,9)?get(e,10):null, pc:e.readRip(), retired:e.instructionsRetired(),
  eax:Number(e.readGpr(0)), enabled:Boolean(e.readFlags()&0x200n), hardStatus:e.cpuStatus(),
};}

class Eager {
  constructor(actions,start,first,period){
    Object.assign(this,{actions,clock:start,next:first,period,issued:0,lastRetired:0,offers:0n,
      pc:BigInt(BASE),retired:0n,eax:0,enabled:false,shadow:false,pending:false,
      hardStatus:0,unread:0n,steps:0,genuineEdges:0});
  }
  comparison(){return {
    clock:this.clock,issued:this.issued,lastRetired:this.lastRetired,offers:this.offers,
    phase:this.unread?3:this.pending?2:this.next===null?0:1,shadow:this.shadow,next:this.next,
    pc:this.pc,retired:this.retired,eax:this.eax,enabled:this.enabled,hardStatus:this.hardStatus,
  };}
  take(){const id=this.unread;this.unread=0n;return id;}
  run(grant, explicitPoll=false){
    if(grant===0&&!explicitPoll)return 'budget';
    if(this.unread)return 'wait';
    this.issued=0;this.lastRetired=0;
    for(;;){
      while(this.next!==null&&this.next<=this.clock){
        this.pending=true;
        this.next+=this.period;if(this.next>MAX)this.next=null;
        this.genuineEdges++;
      }
      if (this.enabled&&!this.shadow&&this.pending){
        this.pending=false;this.unread=++this.offers;return 'offer';
      }
      if(this.issued===grant)return 'budget';
      const op=this.actions[this.steps];
      if(!ordinary.has(op))return 'fence';
      if(this.clock===MAX)return 'clock';
      let shadow=false;
      if(op==='sti'){shadow=!this.enabled;this.enabled=true;}
      if(op==='cli')this.enabled=false;
      if(op==='mov')this.eax=0x11223344;
      if(op==='add')this.eax=(this.eax+7)>>>0;
      if(op==='inc')this.eax=(this.eax+1)>>>0;
      this.clock++;this.shadow=shadow;this.retired++;this.steps++;
      this.issued++;this.lastRetired++;this.pc+=BigInt(enc[op].length);
    }
  }
}
function setup(actions,start,first,period){
  const e=machine(actions,start),o=new Eager(actions,start,first,period);
  assert.equal(e.irqBoundaryPeriodic(first,period),1);
  assert.deepEqual(observe(e),o.comparison());
  return {e,o};
}
function run({e,o}, grant, poll=false) {
  const expected=o.run(grant,poll), actual=poll?e.irqBoundaryPoll():e.irqBoundaryDrive(grant);
  assert.equal(actual,STATUS[expected]);
  assert.deepEqual(observe(e),o.comparison());
  return expected;
}
function take({e,o}){
  const want=o.take(),got=BigInt.asUintN(64,e.irqBoundaryTake());
  assert.equal(got,want);assert.deepEqual(observe(e),o.comparison());return got;
}

test('every grant prefix with distinct literal programs, first phases, and cadence', () => {
  const programs=[
    ['sti','nop','cli','sti','nop','inc','hlt'],
    ['sti','sti','nop','add','inc','ret'],
    ['mov','inc','add','nop','nop','hlt'],
    ['cli','inc','sti','cli','nop','sti','mov','add','jump'],
    ['sti','nop','mov','cli','mov','sti','add','store'],
  ];
  let calls=0;
  for(const actions of programs)for(const first of [0n,1n,2n,3n,8n])for(const period of [1n,2n,3n,17n])
  for(let grant=0;grant<=actions.length+1;grant++){
    const m=setup(actions,0n,first,period);
    const outcome=run(m,grant);
    run(m,0);
    if(outcome==='offer'){
      assert.equal(run(m,1),'wait');assert.notEqual(take(m),0n);assert.equal(take(m),0n);
    }
    calls++;
  }
  assert.equal(calls,920);
});
test('split/resume law against an independent eager guest and its actual future fences', () => {
  let cases=0,offers=0;
  for(const exit of ['hlt','ret','jump'])for(const first of [0n,2n,5n,19n])for(const period of [1n,2n,4n,11n]){
    const a=['nop','mov','sti','inc','add','cli','nop','nop','nop','sti','inc','add','inc','cli','add','sti','sti','nop',exit];
    const m=setup(a,0n,first,period),s=setup(a,0n,first,period);
    const drain=(m,grants)=>{const opened=[];for(const ask of grants){
      if(ask===0){run(m,0);continue;}
      let remain=ask;
      for(;;){
        const result=run(m,remain);
        if(result==='fence')return opened;
        if(result==='budget')break;
        assert.equal(result,'offer');opened.push([observe(m.e).clock,observe(m.e).pc,take(m)]);
        remain-=Number(get(m.e,1));if(remain===0)break;
      }
    }return opened;};
    const num=drain(m,[0,1,0,2,0,5,2,4,3,2,17]),whole=drain(s,[1234]);
    assert.deepEqual(num,whole);
    const project=({issued,lastRetired,...v})=>v;assert.deepEqual(project(observe(m.e)),project(observe(s.e)));
    offers+=num.length;cases++;
  }
  assert.equal(cases,48);assert.ok(offers>30);
});
test('no per-retirement list visit during masked runs or during a long eligible interval', () => {
  const n=32768,a=Array.from({length:n},(_,i)=>i%2?'inc':'nop');a.push('sti','nop','hlt');
  const masked=setup(a,0n,1n,1n);
  assert.equal(run(masked,n),'budget');
  assert.equal(masked.o.genuineEdges,n);
  assert.equal(masked.e.instructionsRetired(),BigInt(n));
  assert.deepEqual([get(masked.e,6),get(masked.e,7),get(masked.e,8),get(masked.e,11)], [1n,3n,1n,2n]); // plans, visited slots, folds, all checks
  assert.equal(get(masked.e,4),2n);
  assert.equal(run(masked,7),'offer');
  assert.equal(masked.e.instructionsRetired(),BigInt(n+2));
  assert.deepEqual([get(masked.e,6),get(masked.e,7),get(masked.e,8),get(masked.e,11)], [3n,9n,3n,5n]);
  assert.equal(take(masked),1n);

  const long=['sti','nop',...Array(8192).fill('inc'),'ret'];
  const open=setup(long,0n,8192n,500n);
  assert.equal(run(open,8195),'offer');assert.equal(open.e.instructionsRetired(),8192n);
  assert.deepEqual([get(open.e,6),get(open.e,7),get(open.e,8),get(open.e,11)], [3n,9n,1n,4n]);
  assert.equal(take(open),1n);
});
test('precise reached return/HLT/data fences, no new memory operand or hidden period', () => {
  for(const f of ['ret','hlt','store','jump']){
    for(const first of [3n,4n]){
      const m=setup(['mov','add','inc',f,'nop'],0n,first,1n);
      assert.equal(run(m,22),'fence');assert.equal(m.e.readRip(),0x10bn);
      assert.equal(m.e.getPhysical8(0x3f0n),0); // there was no data operand
      assert.equal(get(m.e,4),first===3n?2n:1n);
      assert.equal(take(m),0n);
      assert.equal(m.e.irqBoundaryPeriodicEnd(),first===3n?0:1);
      if(first===4n){assert.equal(m.e.irqBoundaryLeave(),1);}
    }
  }
});
test('maximum reachable virtual instant and one remaining deadline do not wrap', () => {
  for(const period of [1n,2n,17n,MAX]){
    const m=setup(['sti','nop','inc','nop','hlt'],MAX-3n,MAX-2n,period);
    assert.equal(run(m,9),'offer');assert.equal(take(m),1n);
    const outcome=run(m,8);
    if(outcome==='offer'){
      assert.equal(m.e.instructionsRetired(),3n);assert.equal(take(m),2n);
    }
    assert.equal(run(m,3),'clock');assert.equal(get(m.e,0),MAX);
    assert.equal(m.e.instructionsRetired(),3n);
    assert.equal(m.e.irqBoundaryPeriodicEnd(),1);assert.equal(m.e.irqBoundaryLeave(),1);
  }
});
test('arming does not replace a source or encourage polling a closed outstanding claim', () => {
  const e=machine(['sti','nop','hlt'],9n);
  assert.equal(e.irqBoundaryPeriodic(8n,1n),0);
  assert.equal(e.irqBoundaryPeriodic(10n,0n),0);
  assert.equal(e.irqBoundaryPeriodic(9n,3n),1);
  assert.equal(e.irqBoundaryPeriodicEnd(),0); // current due is not a future cancellation
  assert.equal(e.irqBoundaryArm(9n),0n);assert.equal(e.irqBoundaryPeriodic(9n,4n),0);
  assert.equal(e.irqBoundaryDrive(0),STATUS.budget);
  assert.equal(get(e,4),1n);
  assert.equal(e.irqBoundaryPoll(),STATUS.budget);
  assert.equal(get(e,4),2n);
  assert.equal(e.irqBoundaryDrive(3),STATUS.offer);
  assert.equal(e.irqBoundaryPeriodicEnd(),0);
  assert.equal(e.irqBoundaryTake(),1n);
  assert.equal(e.irqBoundaryTake(),0n);
  assert.equal(e.irqBoundaryPeriodicEnd(),1);
  assert.equal(e.irqBoundaryArm(10n),2n);
  assert.equal(e.irqBoundaryPoll(),STATUS.offer);
  assert.equal(e.irqBoundaryTake(),2n);
  assert.equal(e.irqBoundaryLeave(),1);
});
