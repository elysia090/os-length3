// Independent eager arithmetic and a test-only counter around *executed* Wasm
// instructions. The shipped module has no counters and is verified separately.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {instructions} from './shape.mjs';

const entry=0x500000n, frame=64, cpu=256, lastPc=0x1bada55n;
const forms={
  overwritten:[Array(47).fill('add'),5],
  carry_saved:[['adc','inc','dec'],6],
  carry_read:[['inc','add','sbb'],5],
  borrow_preserved:[['sbb','inc'],0],
  carry_unchanged:[['inc','dec','inc'],2],
  parity_consumer:[['add','adc','dec'],10],
};
const lanes=0x8d5n, max=(1n<<64n)-1n;
const positions=[0n,2n,4n,6n,7n,11n], measured=[4096,4104];
const unsigned=n=>BigInt.asUintN(64,n), signed=n=>BigInt.asIntN(64,n);
const rf=(word,bit)=>Boolean(word & (1n<<bit));
const width={inc:3,dec:3,add:4,adc:4,sbb:4};
const reg={inc:3,dec:11,add:0,adc:0,sbb:2};
function state(seed) {
  const data=Array.from({length:16},(_,i)=>unsigned(0x5555555555555555n*BigInt(1+i+seed)));
  const vals=[0n,max,max-1n,(1n<<63n)-1n,1n<<63n,15n,2n];
  for(const [i,n] of [0,2,3,11].entries()) data[n]=vals[(seed+i)%vals.length];
  return {data,flags:seed%2?0xfd7n:0x202n,pc:entry,last:lastPc,count:0,conditions:[]};
}
function step(s,ops,cc) {
  let j=0,off=0;
  while(j<ops.length && entry+BigInt(off)!==s.pc)off+=width[ops[j++]];
  const here=entry+BigInt(off);assert.equal(s.pc,here);
  if(j===ops.length){
    const c=rf(s.flags,0n),p=rf(s.flags,2n),z=rf(s.flags,6n),o=rf(s.flags,11n);
    const taken=({0:o,2:c,5:!z,6:c||z,10:p})[cc];
    assert.notEqual(taken,undefined);
    s.pc=taken?entry:here+6n;s.conditions.push(taken);
  } else {
    const op=ops[j],i=reg[op],a=s.data[i],cin=BigInt(rf(s.flags,0n));
    const y=(op==='add'||op==='inc'||op==='dec')?1n:cin;
    const sub=op==='dec'||op==='sbb',wide=sub?a-y:a+y,r=unsigned(wide);
    const fullSigned=sub?signed(a)-y:signed(a)+y;
    const prs=[op==='inc'||op==='dec'?rf(s.flags,0n):(wide<0n||wide>max),
      ((r&255n).toString(2).replaceAll('0','').length%2)===0,
      sub?(a%16n)<y:(a%16n)+y>=16n,
      r===0n,r>=(1n<<63n),fullSigned<-(1n<<63n)||fullSigned>=(1n<<63n)];
    s.flags=(s.flags&~lanes)|prs.reduce((x,v,i)=>v?x|(1n<<positions[i]):x,0n);
    s.data[i]=r;s.pc=here+BigInt(width[op]);
  }
  s.last=here;s.count++;
}
const leb=n=>{const a=[]; do{let x=n&127; n>>>=7; a.push(x|(n?128:0));}while(n); return a;};
function readU(b,at){let x=0,s=0;for(;;){const v=b[at++];x+=(v&127)*2**s;if(v<128)return [x,at];s+=7;}}
function addCounters(raw){
  const {operations}=instructions(raw),insert=new Map();
  const initial=operations.flatMap((ins,i)=>ins.op===0x29 && ins.memoryOffset===136 ? [operations[i+1]] : []);
  assert.equal(initial.length,1,'RFLAGS is read once from the architectural CPU frame');
  assert.equal(initial[0].op,0x21);
  const flagsLocal=initial[0].immediate; // derive the observed local; numbering is not a contract
  for(const {op,immediate,offset} of operations) {
    const slot=op===0x69?0:op===0x21&&immediate===flagsLocal?1:-1;
    if(slot<0)continue;
    const addr=leb(measured[slot]); // signed-positive SLEB; 4096..4104 encode with sign bit clear
    insert.set(offset,[0x41,...addr,0x41,...addr,0x28,2,0,0x41,1,0x6a,0x36,2,0]);
  }
  const out=[...raw.subarray(0,8)];
  for(let p=8;p<raw.length;){
    const id=raw[p++],[len,start]=readU(raw,p),end=start+len;
    if(id!==10)out.push(id,...leb(len),...raw.subarray(start,end));
    else {
      const [nf,first]=readU(raw,start);assert.equal(nf,1);
      const [n,body]=readU(raw,first);assert.equal(body+n,end);
      const bytes=[];for(let k=body;k<end;k++){if(insert.has(k)) bytes.push(...insert.get(k)); bytes.push(raw[k]);}
      const sec=[1,...leb(bytes.length),...bytes];out.push(10,...leb(sec.length),...sec);
    }
    p=end;
  }
  return Uint8Array.from(out);
}
function machine(bytes){
  const memory=new WebAssembly.Memory({initial:1,maximum:1});
  const v=new WebAssembly.Instance(new WebAssembly.Module(bytes),{engine:{memory}}).exports;
  return {run:v.run,ram:Buffer.from(memory.buffer)};
}
function execute(m,input,fuel,expected,measuring){
  const ram=m.ram;ram.fill(0x5a);ram.writeUInt32LE(cpu,frame);ram.writeUInt32LE(2048,frame+4);
  ram.writeBigUInt64LE(lastPc,frame+16);input.data.forEach((v,i)=>ram.writeBigUInt64LE(v,cpu+8*i));
  ram.writeBigUInt64LE(input.pc,cpu+128);ram.writeBigUInt64LE(input.flags,cpu+136);
  if(measuring)measured.forEach(a=>ram.writeUInt32LE(0,a));
  const oracle=Buffer.from(ram);
  expected.data.forEach((v,i)=>oracle.writeBigUInt64LE(v,cpu+8*i));
  oracle.writeBigUInt64LE(expected.pc,cpu+128);oracle.writeBigUInt64LE(expected.flags,cpu+136);
  oracle.writeBigUInt64LE(expected.last,frame+16);
  assert.equal(m.run(frame,fuel),expected.count);
  const counts=measured.map(a=>ram.readUInt32LE(a));
  if(measuring)measured.forEach((a,i)=>oracle.writeUInt32LE(counts[i],a));
  if(!ram.equals(oracle)){const at=ram.findIndex((v,i)=>v!==oracle[i]);assert.fail('unexpected memory byte '+at+': got '+ram[at]+', expected '+oracle[at]);}
  return counts;
}
let snapshots=0;
for(const row of readFileSync(0,'utf8').trim().split(/\r?\n/)){
  const [name,h]=row.split(' '),[ops,cc]=forms[name],raw=Buffer.from(h,'hex'),original=machine(raw),tracked=machine(addCounters(raw));
  const end=entry+BigInt(ops.reduce((s,o)=>s+width[o],6));const taken=new Set();
  for(let seed=0;seed<7;seed++){
    const orig=state(seed),s=state(seed);
    for(let fuel=0;fuel<=3*(ops.length+1)+2;fuel++){
      execute(original,orig,fuel,s,false);execute(tracked,orig,fuel,s,true);
      if(s.pc!==end)step(s,ops,cc);snapshots++;
    }
    s.conditions.forEach(t=>taken.add(t));
  }
  assert.ok(taken.size>=1);
  if(name==='overwritten'){
    const input=state(0),s=state(0),fuel=4*(ops.length+1);
    for(let j=0;j<fuel;j++)step(s,ops,cc);
    assert.equal(s.count,fuel);assert.equal(s.pc,entry);assert.equal(s.conditions.length,4);
    const [parity,flagsSets]=execute(tracked,input,fuel,s,true);
    console.log(JSON.stringify({case:name,emittedModuleBytes:raw.length,instructions:fuel,guestAdds:4*ops.length,branches:s.conditions.length,
      executedParityPopcounts:parity,executedFlagsLocalSetsIncludingEntry:flagsSets}));
    assert.equal(parity,1,'untaken exit work is not executed on interior loop iterations');
    assert.equal(flagsSets,6,'one input copy, four observed ZF updates, one full exit');
  }
}
console.log('deferred register flags:',snapshots,'original + instrumented Wasm prefix pairs');
