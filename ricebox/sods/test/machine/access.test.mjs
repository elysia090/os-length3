import test from 'node:test';
import assert from 'node:assert/strict';
import {empty,fresh,work} from './instance.mjs';
import {image,root,start,off,cells,first,second,replacement,nx,sample} from './access-image.mjs';
import {readCases} from './pages.mjs';
const u64=x=>BigInt.asUintN(64,x);
function machine(p=image()){
  const m=empty();assert.equal(m.initPhysical(p.frames,39),1);
  for(const [a,v] of p.words)assert.equal(m.putPhysical64(a,v),1);
  for(const [a,v] of p.bytes)assert.equal(m.putPhysical8(a,v),1);
  assert.equal(m.selectPageRoot(root),1);return m;
}
const bytes=(m,at,n)=>Array.from({length:n},(_,i)=>m.getPhysical8(at+BigInt(i)));
const diff=(m,last)=>work(m).map((v,i)=>v-last[i]);
test('each hardware access type and CPL checks effective parent and leaf rights, on cold and warm translations',()=>{
  const v=start+off;
  for(const idx of [0,1,2,3])for(const [lim,req,ok,denied,err] of [
    [5n,(m,w)=>m.writeOperand(v,8,0,w,sample),0,1,3],
    [3n,(m,c)=>m.readOperand(v,8,c),0,3,5],
    [nx|7n,(m,q)=>q?m.fetchBytes(v,8,3):m.readOperand(v,8,3),0,1,21]
  ]){
    const flags=[7n,7n,7n,7n,7n];flags[idx]=lim;
    const m=machine(image({flags}));
    assert.equal(req(m,denied),-6);assert.equal(m.faultError(),err);assert.equal(m.cr2(),v);
    assert.equal(req(m,ok),0);const before=work(m);
    assert.equal(req(m,denied),-6);assert.equal(m.faultVector(),14);assert.equal(m.faultError(),err);
    assert.deepEqual(diff(m,before),[0,1,0]);
  }
});
test('a first write dirties only the leaf, once, even following a read/fetch; hardware bits are not rescanned',()=>{
  const m=machine(),v=start+off;
  assert.equal(m.fetchBytes(v,4,3),0);assert.equal(m.lastValue(),0xa4287316n);
  assert.deepEqual(cells.map(a=>m.getPhysical8(a)),[39,39,39,39,7]);
  assert.equal(m.accessDirtyWrites(),4n);const before=work(m);
  assert.equal(m.readOperand(v,4,3),0);assert.equal(m.writeOperand(v,2,3,1,0x8b74n),0);
  assert.equal(m.writeOperand(v+2n,1,3,1,0x9dn),0);assert.equal(m.readOperand(v,4,3),0);
  assert.equal(m.lastValue(),0xa49d8b74n);assert.deepEqual(cells.map(a=>m.getPhysical8(a)),[39,39,39,103,7]);
  assert.equal(m.accessDirtyWrites(),5n);assert.deepEqual(diff(m,before),[0,4,0]);
  m.putPhysical8(cells[3],7);assert.equal(m.writeOperand(v,1,3,1,1n),0);
  assert.equal(m.getPhysical8(cells[3]),7,'clearing in physical RAM alone does not rearm cached A/D');
  m.invalidateLinear(v);assert.equal(m.writeOperand(v,1,3,1,2n),0);assert.equal(m.getPhysical8(cells[3]),103);
});
test('selective invalidation changes the right mapping and rights, without evicting an unrelated same-index tag or neighbor',()=>{
  const m=machine(),v=start+off,other=v+4096n;
  assert.equal(m.readOperand(v,1,3),0);assert.equal(m.lastValue(),0x16n);
  assert.equal(m.readOperand(other,1,3),0);m.putPhysical64(cells[3],replacement|5n);
  assert.equal(m.invalidateLinear(v+(32n<<12n)),1); // aliasing an index is not permission to evict
  let w=work(m);assert.equal(m.readOperand(v,1,3),0);assert.equal(m.lastValue(),0x16n);
  assert.deepEqual(diff(m,w),[0,1,0]);
  assert.equal(m.invalidateLinear(v+6n),1);w=work(m);
  assert.equal(m.readOperand(other,1,3),0);assert.deepEqual(diff(m,w),[0,1,0]);
  assert.equal(m.readOperand(v,1,3),0);assert.equal(m.lastValue(),0x61n);
  assert.equal(m.writeOperand(v,1,3,1,19n),-6);assert.equal(m.faultError(),7);
  assert.equal(m.getPhysical8(replacement+off),0x61);
});
test('whole singular huge leaf covers scalar seams; invalidating a subpage removes its cached parent',()=>{
  for(const [name,cell,frame,d] of [['large-2m-start',0x24000n+23n*8n,0x200000n,3],
                                    ['large-1g-start',0x20000n+8n*8n,0n,2]]){
    const m=fresh(),[,v]=readCases.find(c=>c[0]===name);m.selectPageRoot(root);
    const x=(v&~4095n)+4092n,w=work(m);
    assert.equal(m.writeOperand(x,8,3,1,sample),0);assert.deepEqual(diff(m,w),[1,0,d]);
    assert.equal(m.getPhysical8(cell)&96,96);assert.equal(m.readOperand(x,8,3),0);
    assert.equal(u64(m.lastValue()),sample);
    m.putPhysical64(cell,frame|0x1085n);m.invalidateLinear(x+4096n);
    const b=work(m);assert.equal(m.writeOperand(x,8,3,1,0n),-6);
    assert.deepEqual(diff(m,b),[1,0,d]);assert.equal(m.faultError(),7);
  }
});
test('scalar seams resolve nonconsecutive frames in byte order, commit no partial payload on failure',()=>{
  const v=start+4092n;
  for(const mode of ['ok','none','ro','nx']){
    const flags=[7n,7n,7n,7n,mode==='none'?0n:mode==='ro'?5n:mode==='nx'?7n|nx:7n];
    const m=machine(image({flags}));let before=work(m);
    assert.equal(m.readOperand(start+off,8,3),0);const previous=m.lastValue(),raw=[...bytes(m,first+4092n,4),...bytes(m,second,4)];
    before=work(m);
    if(mode==='ok'||mode==='nx'){
      assert.equal(m.writeOperand(v,8,3,1,sample),0);assert.deepEqual(diff(m,before),[1,1,4]);
      assert.deepEqual([...bytes(m,first+4092n,4),...bytes(m,second,4)],[240,43,10,196,133,57,118,209]);
      assert.equal(m.readOperand(v,8,3),0);assert.equal(u64(m.lastValue()),sample);
      if(mode==='nx'){assert.equal(m.fetchBytes(v,8,3),-6);assert.equal(m.faultError(),21);assert.equal(u64(m.lastValue()),sample);}
    }else{
      assert.equal(m.writeOperand(v,8,3,1,sample),mode==='ro'?-6:-3);
      assert.equal(m.cr2(),v+4n);assert.equal(m.faultError(),mode==='ro'?7:6);
      assert.deepEqual([...bytes(m,first+4092n,4),...bytes(m,second,4)],raw);
      assert.equal(m.getPhysical8(cells[3])&64,64,'first permitted translation saw write intent');
      assert.equal(m.getPhysical8(cells[4])&64,0);assert.equal(m.lastValue(),previous);
    }
  }
});
test('bounded width, full64 value, instance isolation and diagnostic exception state',()=>{
  const m=machine(),q=machine(),v=start+off;
  for(const n of [1,2,4,8]){
    assert.equal(m.writeOperand(v,n,0,1,sample),0);assert.equal(m.readOperand(v,n,0),0);
    assert.equal(u64(m.lastValue()),BigInt.asUintN(n*8,sample));
  }
  assert.equal(q.readOperand(v,8,0),0);assert.equal(u64(q.lastValue()),0xd4319a87a4287316n);
  assert.equal(m.readOperand(start+8192n,8,3),-3);const p=m.cr2(),prior=m.lastValue();
  for(const [width,cpl,wp,expected] of [[3,0,1,-7],[8,1,1,-7],[8,0,2,-7]]){
    assert.equal(m.writeOperand(v,width,cpl,wp,9n),expected);assert.equal(m.faultVector(),0);assert.equal(m.cr2(),p);
  }
  assert.equal(m.readOperand(0x00007ffffffffffcn,8,3),-2);assert.equal(m.faultVector(),13);
  assert.equal(m.cr2(),p,'#GP does not replace CR2');assert.equal(m.lastValue(),prior);
  const no=empty();assert.equal(no.readOperand(v,1,0),-1);assert.equal(no.readOperand(0x00007ffffffffffcn,8,3),-1);assert.equal(no.faultVector(),0);
});

test('a recursive physical cell used at four levels is counted only when its bits change',()=>{
  const m=empty();assert.equal(m.initPhysical(4,39),1);
  // index zero at all levels, so the root's first entry also is the leaf.
  m.putPhysical64(root,root|7n);m.selectPageRoot(root);
  assert.equal(m.readOperand(0x18n,1,3),0);assert.equal(m.accessDirtyWrites(),1n);
  assert.equal(m.writeOperand(0x18n,1,3,1,0x91n),0);
  assert.equal(m.accessDirtyWrites(),2n);assert.equal(m.getPhysical8(root),103);
  assert.equal(m.getPhysical8(root+0x18n),0x91);
  m.putPhysical64(root,root|7n);m.invalidateLinear(0x18n);
  const a=m.accessDirtyWrites();assert.equal(m.writeOperand(0x18n,1,3,1,0x92n),0);
  assert.equal(m.accessDirtyWrites()-a,1n,'first write combines A,D even on a recursive leaf');
});

test('split data settles both virtual permissions before the physical bus; fetch cannot skip its first byte',()=>{
  for(const later of [0n,3n,5n,7n]){
    const flags=[7n,7n,7n,7n,later],p=image({flags,seam:true});
    p.words.push([cells[3],0x100070007n]);const va=p.va,m=machine(p);
    const results=[m.readOperand(va,8,3),m.writeOperand(va,8,3,1,sample),m.fetchBytes(va,8,3)];
    assert.deepEqual(results,later===0n?[-3,-3,-5]:later===3n?[-6,-6,-5]:later===5n?[-5,-6,-5]:[-5,-5,-5]);
    assert.equal(m.getPhysical8(second),33);assert.equal(m.faultVector(),0);
  }
});
