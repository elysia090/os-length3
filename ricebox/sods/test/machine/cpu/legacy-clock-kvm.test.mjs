// Real in-kernel PIT and cascaded PIC, not userspace-injected vectors.
// Wall time and single-stepped REP arrival are explicitly separate from the
// deterministic architecture clock; the guest's retired bytes/frames are not.
import test from 'node:test';import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';import {tmpdir} from 'node:os';import {join} from 'node:path';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,entry} from './fixture.mjs';
import {arg,cases32,cases64,scenario} from './legacy-cases.mjs';
const make=await openMachine(compiler),f=fixture('legacy-irq'),long=fixture('legacy-long');
function hardware(f,a,last,mode,first){
  const dir=mkdtempSync(join(tmpdir(),'sods-pit-'));
  try{
    const path=join(dir,'ram');writeFileSync(path,f.ram);
    const words=[path,entry.toString(16),arg(f,a).toString(16),f.syms[last].toString(16)];
    if(mode)words.push(mode,f.syms[first].toString(16));
    const out=execFileSync(process.env.KVM_LEGACY_IRQ,words,{encoding:'utf8',timeout:2800,killSignal:'SIGKILL'}).trimEnd().split('\n');
    assert.equal(out.length,3);
    const p=/^rip=([0-9a-f]+) flags=([0-9a-f]+) rsp=([0-9a-f]+) bx=([0-9a-f]+)$/.exec(out[0]);assert.ok(p);
    const [ip,flags,sp,bx]=p.slice(1).map(v=>BigInt('0x'+v));assert.equal(ip,f.syms[last]);
    const data=Buffer.from(out[1],'hex'),area=Buffer.from(out[2],'hex');
    assert.equal(data.length,64);assert.equal(area.length,257);return {flags,sp,bx,data,area};
  }finally{rmSync(dir,{recursive:true,force:true});}
}
for(const [rom,entries] of [[f,cases32],[long,cases64]])for(const c of entries){
  test('real CPU and in-kernel 8254/8259: '+c[0],async()=>{
    const hw=hardware(rom,...c.slice(1)),v=await scenario(make,rom,c,4096);
    assert.equal(v.m.readGpr(3),hw.bx);assert.equal(v.m.readFlags(),hw.flags);assert.equal(v.m.readGpr(4),hw.sp);
    assert.deepEqual(v.data,hw.data);
    assert.deepEqual(Buffer.from(Array.from({length:257},(_,i)=>v.m.physical8(0x20000n+BigInt(i)))),hw.area);
  });
}
test('real TSS I/O bitmap denies the guest IN; the independent CPU frame agrees on IP and #GP(0)',async()=>{
  const h=hardware(long,4,'gp_hlt'),m=make({...args(long,4),legacyClock:true}),r=await m.run();
  assert.equal(h.bx,13n);assert.equal(r.status,'fault');assert.equal(r.vector,13);
  assert.equal(h.data.readBigUInt64LE(8),BigInt(r.error));assert.equal(h.data.readBigUInt64LE(16),r.ip);
  assert.equal(r.ip,long.syms.unauthorized_port);
});
