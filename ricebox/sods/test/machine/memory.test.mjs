import test from 'node:test';
import assert from 'node:assert/strict';
import {compiled,empty,fresh,work} from './instance.mjs';
import {ramBytes,A,B,readCases,bCase,faultCases,external,tableOutside} from './pages.mjs';
const named=s=>readCases.find(c=>c[0]===s);

test('physical RAM is bounded, zero-filled, machine-owned; no host imports or partial writes',()=>{
  assert.deepEqual(WebAssembly.Module.imports(compiled),[]);
  const p=empty(),q=empty();
  assert.equal(p.getPhysical8(0n),-5);assert.equal(p.translateRead(0n),-1n);
  assert.equal(p.selectPageRoot(0n),0);
  for(const [pages,bits] of [[0,39],[262145,39],[1,35],[1,53]])assert.equal(p.initPhysical(pages,bits),0);
  assert.equal(p.initPhysical(1,36),1);assert.equal(q.initPhysical(1,52),1);
  assert.equal(p.initPhysical(1,39),0);assert.equal(p.getPhysical8(0n),0);
  assert.equal(p.putPhysical64(4088n,0x0102030405060708n),1);
  assert.equal(p.putPhysical64(4089n,0n),0);assert.equal(p.putPhysical8(4096n,88),0);
  assert.equal(p.putPhysical8(0n,256),0);assert.equal(p.putPhysical8(1n<<32n,88),0);
  assert.equal(p.getPhysical8(1n<<32n),-5);assert.equal(q.getPhysical8(4095n),0);
  assert.deepEqual(Array.from({length:8},(_,i)=>p.getPhysical8(4088n+BigInt(i))),[8,7,6,5,4,3,2,1]);
});

test('independent declared frame, offset, byte; exactly 4, 3 or 2 cell reads on cold paths',()=>{
  const m=fresh();
  for(const [name,va,pa,value,reads] of [...readCases,bCase]){
    assert.equal(m.selectPageRoot(name==='root-B'?B:A),1);
    const old=work(m);assert.equal(m.translateRead(va),pa,name);
    assert.equal(m.readLinear8(va),value,name);
    assert.deepEqual(work(m).map((n,i)=>n-old[i]),[1,1,reads],name);
  }
});

test('warm entries cover whole huge leaves, share actual data aliases, never alias equal low32 or a direct-slot collision',()=>{
  const m=fresh();m.selectPageRoot(A);
  const cases=(...names)=>names.map(n=>named(n));
  for(const [k,names,expected] of [
    [2,['large-1g-start','large-1g-other-2m'],[1,1,2]],
    [3,['large-2m-start','large-2m-other-4k','large-2m-end'],[1,2,3]],
    [4,['small','same-frame-offset','physical-alias','small'],[2,2,8]],
    [4,['small','same-slot-other-frame','small','equal-low32-not-same-page','small'],[5,0,20]]
  ]){
    m.selectPageRoot(A);const before=work(m);
    for(const [name,va,,value] of cases(...names))assert.equal(m.readLinear8(va),value,name);
    assert.deepEqual(work(m).map((n,i)=>n-before[i]),expected,'leaf reads '+k);
  }
  const [,v,pa]=named('small'),[,alias]=named('physical-alias');
  assert.equal(m.readLinear8(alias),0xb3);
  const before=work(m);assert.equal(m.putPhysical8(pa,201),1);
  assert.deepEqual([m.readLinear8(v),m.readLinear8(alias)],[201,201]);
  assert.deepEqual(work(m).map((n,i)=>n-before[i]),[0,2,0]);
});

test('distinct roots and fresh instances cannot leak translations or data; root rejection leaves prior state intact',()=>{
  const m=fresh(),other=fresh();const [,v,pa]=named('small');
  m.selectPageRoot(A);other.selectPageRoot(B);assert.equal(m.readLinear8(v),0xb3);
  for(const bad of [A+1n,BigInt(ramBytes),0x100001000n])assert.equal(m.selectPageRoot(bad),0);
  assert.equal(m.readLinear8(v),0xb3);assert.deepEqual(work(m),[1,1,4]);
  m.selectPageRoot(B);assert.equal(m.readLinear8(v),0x74);assert.deepEqual(work(m),[2,1,8]);
  assert.equal(other.readLinear8(v),0x74);assert.deepEqual(work(other),[1,0,4]);
  assert.equal(m.putPhysical8(pa,77),1);m.selectPageRoot(A);assert.equal(m.readLinear8(v),77);
  other.selectPageRoot(A);assert.equal(other.readLinear8(v),0xb3);
  // Same-root reload empties the model cache without sweeping guest RAM.
  m.selectPageRoot(A);const before=work(m);assert.equal(m.readLinear8(v),77);
  assert.deepEqual(work(m).map((n,i)=>n-before[i]),[1,0,4]);
});

test('stops at first absent/reserved entry, canonicality before walking; no negative cache or invented RAM',()=>{
  const m=fresh();m.selectPageRoot(A);
  for(const [name,v,reason,reads] of faultCases){
    const before=work(m);assert.equal(m.translateRead(v),BigInt(reason),name);
    assert.equal(m.readLinear8(v),reason,name);
    assert.deepEqual(work(m).map((n,i)=>n-before[i]),[reads?2:0,0,reads*2],name);
  }
  const [,v,pa]=external;assert.equal(m.translateRead(v),pa);assert.equal(m.readLinear8(v),-5);
  assert.equal(m.getPhysical8(pa&0xffffffffn),0x4d,'discarding high physical bits would read real, wrong RAM');
  const before=work(m);assert.equal(m.translateRead(tableOutside),-5n);
  assert.deepEqual(work(m).map((n,i)=>n-before[i]),[1,0,1],'truncated >4GiB table pointer');
});

test('successful supervisor data walk sets A in actual page-table bytes, not dirty; no second writes or walks to obtain the warm value',()=>{
  const m=fresh();m.selectPageRoot(A);
  const at=[A+8n,0x20000n+6n*8n,0x21000n+17n*8n,0x22000n+257n*8n];
  const initial=at.map(p=>m.getPhysical8(p));assert.deepEqual(initial,[7,7,7,135]);
  assert.equal(m.readLinear8(named('small')[1]),0xb3);
  assert.deepEqual(at.map(p=>m.getPhysical8(p)),initial.map(n=>n|32));
  assert.equal(m.getPhysical8(at[3]+7n),128,'leaf bit 63 was retained');
  assert.equal(m.getPhysical8(at[3]+8n),7,'adjacent real PTE did not acquire A or D');
  const before=work(m);assert.equal(m.readLinear8(named('small')[1]),0xb3);
  assert.deepEqual(work(m).map((n,i)=>n-before[i]),[0,1,0]);
});

test('physical width is a machine input, not a silent 32-bit or fixed-host mask',()=>{
  const v=faultCases.find(([name])=>name==='reserved-physical-bit')[1];
  for(const bits of [36,39,48,51]){
    const m=fresh(bits);m.selectPageRoot(A);
    assert.equal(m.translateRead(v),-4n,'first reserved address bit at '+bits);
  }
  const all=fresh(52);all.selectPageRoot(A);
  assert.equal(all.translateRead(v),(1n<<51n)|0x70000n);
  assert.equal(all.readLinear8(v),-5,'valid high GPA without a RAM device');
});

test('an explicit same-root reload sees edited physical tables; refreshing data needs no TLB flush',()=>{
  const m=fresh(),[,v,,value]=named('small'),pte=0x22000n+257n*8n;
  m.selectPageRoot(A);assert.equal(m.readLinear8(v),value);
  // The guest changed a translation but did not retire an invalidation. A
  // resident entry is allowed to remain until CR3 is reloaded in this model.
  assert.equal(m.putPhysical64(pte,0x71007n),1);
  const cached=work(m);assert.equal(m.readLinear8(v),value);
  assert.deepEqual(work(m).map((n,i)=>n-cached[i]),[0,1,0]);
  m.selectPageRoot(A);const before=work(m);
  assert.equal(m.readLinear8(v),0x91);assert.deepEqual(work(m).map((n,i)=>n-before[i]),[1,0,4]);
});

test('large-leaf frame tags keep physical high bits on cold and warm translations',()=>{
  const m=fresh(),high=1n<<35n;
  const p2=0x24000n+23n*8n,p1=0x20000n+8n*8n;
  assert.equal(m.putPhysical64(p2,high|0x201087n),1);
  assert.equal(m.putPhysical64(p1,high|0x1087n),1);
  m.selectPageRoot(A);
  for(const name of ['large-2m-start','large-2m-other-4k','large-1g-start','large-1g-other-2m']){
    const [,va,low]=named(name);assert.equal(m.translateRead(va),high|low);
  }
  assert.deepEqual(work(m),[2,2,5]);
});
