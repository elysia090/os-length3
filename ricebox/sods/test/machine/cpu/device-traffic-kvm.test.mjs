import test from 'node:test';import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';import {join} from 'node:path';
import {tmpdir} from 'node:os';import {execFileSync} from 'node:child_process';
import {compiler,fixture} from './fixture.mjs';import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {serialRun} from './device-cases.mjs';
const make=await openMachine(compiler),f=fixture('device-traffic');
for(const [fromPage,incoming] of [[0x99,0xfe],[0,255],[255,0],[13,10]]){
  test('real CPU port I/O and private raw PTY / page bytes '+fromPage+','+incoming,async()=>{
    const d=mkdtempSync(join(tmpdir(),'sods-pty-'));
    try{
      const file=join(d,'guest.ram'),ram=Buffer.from(f.ram),media=ram.subarray(0x20000,0x21000);
      media.set([fromPage,0x24,0x0,0x36],23);writeFileSync(file,ram);
      const answer=execFileSync(process.env.KVM_UART,[file,'10000',incoming.toString(16)],{encoding:'utf8',timeout:2500,killSignal:'SIGKILL'}).trim().split(' ');
      assert.equal(answer[2],Buffer.from([fromPage,incoming]).toString('hex'));assert.equal(answer[3],'5');
      for(const budget of [1,4096]){
        const {wire,r,m,requests}=await serialRun(make,f,media,incoming,{budget,clock:true});
        assert.deepEqual(wire,[fromPage,incoming]);assert.deepEqual(requests.map(t=>t.kind),['physical-page','uart-tx','uart-tx']);
        assert.equal(r.ip,BigInt('0x'+answer[0]));assert.equal(m.readGpr(3),BigInt('0x'+answer[1]));
      }
    }finally{rmSync(d,{recursive:true,force:true});}
  });
}
test('the same real KVM MOV/REP/alias/page-table workload has identical registers and committed physical bytes after supplied pages',async()=>{
  const d=mkdtempSync(join(tmpdir(),'sods-physical-'));
  try{
    for(const [label,slice,length] of [['rep_pages',0x18010,7],['split_store',0x20ffb,14],['paged_alias',0x20011,20],['lazy_tables',0x21040,4]]){
      const ram=Buffer.from(f.ram);for(let off=0;off<8192;off++)ram[0x20000+off]=(off*97+(off>>12)*19+5)&255;
      if(label==='lazy_tables'){
        ram.fill(0,0x20000,0x22000);ram.writeUInt32LE(0x21003,0x20000);ram.writeUInt32LE(0x10003,0x21040);
      }
      const file=join(d,label);writeFileSync(file,ram);
      const out=execFileSync(process.env.KVM_CORE,[file,f.syms[label].toString(16),'0','halt',slice.toString(16),length.toString(16)],{encoding:'utf8',timeout:2000,killSignal:'SIGKILL'}).trim().split('\n');
      const regs=out[0].split(' ').map(x=>BigInt('0x'+x));assert.equal(out[2],'halt');
      const m=make({entry:f.syms[label],frames:256,physicalBits:39,ram:ram.subarray(0,0x20000),pageSource:{first:32,count:2}});
      let r=await m.run();const frames=[];
      while(r.status==='device'){
        const t=r.request;assert.equal(t.kind,'physical-page');assert.ok(!frames.includes(t.frame));frames.push(t.frame);
        assert.equal(m.devices.reply(t,ram.subarray(4096*t.frame,4096*(t.frame+1))),true);r=await m.run();
      }
      assert.deepEqual(frames,label==='paged_alias'?[32]:[32,33]);assert.equal(r.status,'halt');
      assert.deepEqual(Array.from({length:16},(_,i)=>m.readGpr(i)),regs.slice(0,16));assert.equal(r.ip,regs[16]);assert.equal(m.readFlags(),regs[17]);
      assert.equal(Buffer.from(Array.from({length},(_,i)=>m.physical8(BigInt(slice+i)))).toString('hex'),out[3]);
    }
  }finally{rmSync(d,{recursive:true,force:true});}
});
