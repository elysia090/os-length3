import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';import {tmpdir} from 'node:os';import {spawnSync} from 'node:child_process';
import {empty,work} from './instance.mjs';
import {image,raw,top,root,entry,refs,cells,start,off,first,second,replacement,nx,sample,targetCode} from './access-image.mjs';

const u=x=>BigInt.asUintN(64,x),word=a=>a.reduceRight((x,b)=>(x<<8n)|BigInt(b),0n);
const opts={encoding:'utf8',timeout:2000,killSignal:'SIGKILL'};
const bits=()=>{
  const p=spawnSync(process.env.KVM_READ,['--profile'],opts);assert.ifError(p.error);assert.equal(p.status,0,p.stderr);
  return Number(p.stdout.split(' ')[1]);
};
function runHardware(dir,p,cpl,wp){
  const file=join(dir,'ram');writeFileSync(file,raw(p));
  const a=[entry,p.va,sample,cpl,wp,...refs];
  const r=spawnSync(process.env.KVM_ACCESS,[file,...a.map(x=>x.toString(16))],opts);
  assert.ifError(r.error);assert.equal(r.status,0,r.stderr);
  const [vec,err,cr2,r10,bytes]=r.stdout.trim().split(' ');
  if(vec==='mmio')return {bus:BigInt('0x'+err),width:Number(cr2),write:Number(r10)};
  return {vec:Number(vec),err:parseInt(err,16),cr2:BigInt('0x'+cr2),r10:BigInt('0x'+r10),bytes:Array.from(Buffer.from(bytes,'hex'))};
}
function machine(p,bits){
  const m=empty();assert.equal(m.initPhysical(p.frames,bits),1);
  for(const [a,v] of p.words)assert.equal(m.putPhysical64(a,v),1);
  for(const [a,v] of p.bytes)assert.equal(m.putPhysical8(a,v),1);
  assert.equal(m.selectPageRoot(root),1);return m;
}
function access(m,op,va,cpl,wp){
  return op==='read'?m.readOperand(va,8,cpl):op==='write'?m.writeOperand(va,8,cpl,wp,sample):m.fetchBytes(va,8,cpl);
}
const all=()=>[7n,7n,7n,7n,7n],at=(i,f)=>Object.assign(all(),{[i]:f});
test('same physical input: real CPL0/3 MOV and instruction fetch; vectors, error bits, CR2, A/D and payload',()=>{
  const dir=mkdtempSync(join(tmpdir(),'sods-rights-'));
  try{
    const phys=bits(),set=[];
    const add=(name,op,flags,cpl,wp,status=0,options={})=>set.push({name,op,flags,cpl,wp,status,...options});
    for(const cpl of [0,3])for(const op of ['read','write','fetch'])add('success-'+cpl+op,op,all(),cpl,1);
    for(let i=0;i<4;i++){
      for(const op of ['read','write','fetch']){
        add('kernel-level-'+i+op,op,at(i,3n),3,0,-6);
        add('kernel-allowed-'+i+op,op,at(i,3n),0,1);
        add('not-present-'+i+op,op,at(i,0n),3,1,-3);
      }
      add('wp-'+i,'write',at(i,5n),0,1,-6);
      add('wp-off-'+i,'write',at(i,5n),0,0);
      add('wp-off-user-'+i,'write',at(i,5n),3,0,-6);
      add('nx-super-'+i,'fetch',at(i,7n|nx),0,1,-6);
      add('nx-user-'+i,'fetch',at(i,7n|nx),3,1,-6);
      add('nx-data-'+i,'read',at(i,7n|nx),3,1);
    }
    for(const op of ['read','write','fetch']){
      add('split-success'+op,op,all(),3,1,0,{seam:true});
      add('split-missing'+op,op,at(4,0n),3,1,-3,{seam:true,secondFault:true});
      add('unmapped-first-mapped-last'+op,op,at(3,0n),3,1,-3,{seam:true});
      add('noncanonical'+op,op,all(),3,1,-2,{where:0xffff000000010000n});
      if(phys<52){const bad=7n|(1n<<BigInt(phys));
        add('reserved-before-rights'+op,op,[3n,7n,7n,bad,7n],3,1,-4);
        add('present-before-reserved'+op,op,[3n,7n,7n,bad&~1n,7n],3,1,-3);}
      add('rights-after-lower-nonpresent'+op,op,[3n,7n,0n,7n,7n],3,1,-3);
      for(const upper of [false,true])for(const unmapped of [false,true]){
        const status=upper?(unmapped?-3:0):(op==='fetch'&&unmapped?-3:-2);
        add('canonical-limits'+upper+unmapped+op,op,all(),3,1,status,{seam:true,upper,unmapped});
      }
    }
    for(const huge of [21,30])for(const op of ['read','write','fetch']){
      add('huge-'+huge+op,op,all(),3,1,0,{huge});
      if(op!=='read')add('huge-deny-'+huge+op,op,all(),3,1,-6,{huge});
    }
    // Either side independently faults. Reversing the order gives a different
    // status/error and CR2, rather than just the same error via a different route.
    add('first-absent-second-ro','write',[7n,7n,7n,0n,5n],3,1,-3,{seam:true});
    add('first-ro-second-absent','write',[7n,7n,7n,5n,0n],3,1,-6,{seam:true});
    add('first-xd-second-absent','fetch',[7n,7n,7n,7n|nx,0n],3,1,-6,{seam:true});
    add('first-absent-second-xd','fetch',[7n,7n,7n,0n,7n|nx],3,1,-3,{seam:true});
    add('split-ro','write',at(4,5n),3,1,-6,{seam:true,secondFault:true});
    add('split-nx','fetch',at(4,7n|nx),3,1,-6,{seam:true,secondFault:true});
    let success=0,faults=0,comparedBits=0;const splitWriteAD=[];
    for(const t of set){
      const p=image(t);if(t.upper!==undefined){top(p,t.upper);if(t.unmapped)p.words.push([0x32ff8n,0n]);}
      if(t.huge){
        const i=t.huge===30?1:2,sz=BigInt(t.huge);
        p.va=((start>>sz)<<sz)|first|off;
        p.words.push([cells[i],0x1080n|(t.status===0?7n:t.op==='write'?5n:(7n|nx))]);
      }
      const h=runHardware(dir,p,t.cpl,t.wp),m=machine(p,phys);
      const st=access(m,t.op,p.va,t.cpl,t.wp);assert.equal(st,t.status,t.name);
      const vec=st===0?0:st===-2?13:14;
      const err=vec!==14?0:(st!==-3?1:0)|(t.op==='write'?2:0)|(t.cpl===3?4:0)|(st===-4?8:0)|(t.op==='fetch'?16:0);
      assert.deepEqual([h.vec,h.err],[vec,err],t.name+' real vector/error');
      assert.deepEqual([m.faultVector(),m.faultError()],[h.vec,h.err],t.name);
      if(vec===14){assert.equal(h.cr2,t.secondFault?p.va+4n:p.va,t.name);assert.equal(u(m.cr2()),h.cr2,t.name);}
      const obs=refs.map(g=>m.getPhysical8(g));
      // Fault-path accessed bits are processor dependent. Successful walks
      // and all data bytes are checked exactly. A denied single-page write
      // must never commit guest data, even if it updates paging metadata.
      assert.deepEqual(obs.slice(cells.length),h.bytes.slice(cells.length),t.name+' guest bytes');
      if(!st){
        assert.deepEqual(obs.slice(0,cells.length),h.bytes.slice(0,cells.length),t.name+' A,D');comparedBits++;
        if(t.huge)assert.equal(h.bytes[t.huge===30?1:2]&96,t.op==='write'?96:32,t.name+' leaf A/D');
        if(t.op==='read')assert.equal(u(m.lastValue()),h.r10,t.name);
        if(t.op==='fetch'){
          assert.equal(u(m.lastValue()),word(targetCode),t.name+' instruction bytes');
          assert.equal(h.r10,0x89abcdefn,t.name+' CPU retired target instruction');
        }
        success++;
      }else{
        assert.equal(h.r10,sample,t.name+' instruction did not retire');
        if(t.op==='write' && t.secondFault){
          assert.equal(obs[3]&96,96);assert.equal(obs[4]&64,0);
          // On this processor the first completed translation can set D,
          // while no data retires. Do not make its choice a multi-CPU ABI.
          assert.equal(h.bytes[4]&64,0,t.name+' no dirty on denied leaf');
          splitWriteAD.push([t.name,h.bytes[3]&96,h.bytes[4]&96]);
        }
        faults++;
      }
    }
    console.log(JSON.stringify({hardware:'KVM x86-64 MOV/indirect JMP and real CPL3 -> IDT gate',cases:set.length,success,faults,successfulADComparisons:comparedBits,splitWriteAD}));
  }finally{rmSync(dir,{recursive:true,force:true});}
});

test('actual guest PTE write and INVLPG switch data/rights; Wasm keeps unrelated translations',()=>{
  const dir=mkdtempSync(join(tmpdir(),'sods-remap-'));
  try{
    const phys=bits(),seq=x=>Array.from({length:8},(_,i)=>Number((x>>BigInt(8*i))&255n));
    for(const deny of [false,true]){
      const newPte=replacement|(deny?5n:7n);
      // Read old byte to R10 high byte, update the genuine PTE via its
      // mapped alias, invalidate RDI. Then read the new byte or attempt a store.
      const custom=[0x44,0x0f,0xb6,0x17,0x41,0xc1,0xe2,8,0x48,0xb8,...seq(cells[3]),
        0x48,0xbb,...seq(newPte),0x48,0x89,0x18,0x0f,0x01,0x3f,
        ...(deny?[0xc6,0x07,0xea]:[0x44,0x8a,0x17]),0xcd,0x80];
      const p=image({custom}),h=runHardware(dir,p,0,1),m=machine(p,phys),va=start+off;
      m.readOperand(va+4096n,1,0);assert.equal(m.readOperand(va,1,0),0);const old=m.lastValue();
      assert.equal(m.putPhysical64(cells[3],newPte),1);assert.equal(m.invalidateLinear(va),1);
      const w=work(m);m.readOperand(va+4096n,1,0);
      assert.deepEqual(work(m).map((n,i)=>n-w[i]),[0,1,0]);
      if(deny){
        assert.equal(m.writeOperand(va,1,0,1,0xean),-6);assert.equal(h.vec,14);
        assert.equal(h.err,3);assert.equal(h.cr2,va);assert.equal(h.r10,0x1600n);
      }else{
        assert.equal(m.readOperand(va,1,0),0);assert.equal(h.vec,0);
        assert.equal((old<<8n)|m.lastValue(),h.r10);assert.equal(h.r10,0x1661n);
      }
      assert.equal(m.getPhysical8(replacement+off),0x61);
    }
  }finally{rmSync(dir,{recursive:true,force:true});}
});

test('split data translates both virtual pages before issuing a physical device request',()=>{
  const dir=mkdtempSync(join(tmpdir(),'sods-bus-'));
  try{
    const phys=bits(),external=0x100070000n;
    for(const op of ['read','write'])for(const later of ['present','readonly','absent','denied']){
      const flags=all();flags[4]=later==='absent'?0n:later==='denied'?3n:later==='readonly'?5n:7n;
      const p=image({op,seam:true,flags});p.words.push([cells[3],external|7n]);
      const h=runHardware(dir,p,3,1),m=machine(p,phys),before=refs.slice(cells.length).map(g=>m.getPhysical8(g));
      const st=access(m,op,p.va,3,1);
      if(later==='present'||(op==='read'&&later==='readonly')){
        assert.ok('bus' in h,op+' '+later+': '+JSON.stringify(h,(_,x)=>typeof x==='bigint'?String(x):x));
        assert.equal(h.bus,external+4092n,op+' '+later);assert.equal(h.write,op==='write'?1:0);assert.equal(h.width,4);
        assert.equal(st,-5,op+' '+later);assert.equal(m.faultVector(),0);
      }else{
        const e=(later==='absent'?0:1)|(op==='write'?2:0)|4;
        assert.equal(h.vec,14);assert.equal(h.err,e);assert.equal(h.cr2,p.va+4n);assert.equal(h.r10,sample);
        assert.equal(st,later==='absent'?-3:-6);assert.equal(m.faultError(),e);assert.equal(m.cr2(),h.cr2);
      }
      assert.deepEqual(refs.slice(cells.length).map(g=>m.getPhysical8(g)),before);
    }
  }finally{rmSync(dir,{recursive:true,force:true});}
});
