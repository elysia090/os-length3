// Run a bounded real guest from an independently assembled image. No decoder or
// result from the translator supplies KVM state, expected data or stop causes.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {entry} from './fixture.mjs';

const words=s=>s.split(' ').map(x=>BigInt('0x'+x));
export function runHardware(f,arg=0,mode=null,at=0,length=0) {
  const dir=mkdtempSync(join(tmpdir(),'sods-hw-core-'));
  try{
    const path=join(dir,'ram');writeFileSync(path,f.ram);
    const command=[path,entry.toString(16),arg.toString(16)];
    if(mode)command.push(mode,at.toString(16),length.toString(16));
    const lines=execFileSync(process.env.KVM_CORE,command,{encoding:'utf8',timeout:2000,killSignal:'SIGKILL'}).trimEnd().split('\n');
    const observations=[],steps=[];
    for(let i=0;i<lines.length;){
      if(lines[i].startsWith('step ')){steps.push(words(lines[i++].slice(5)));continue;}
      const regs=words(lines[i++]),data=Buffer.from(lines[i++],'hex');
      assert.equal(regs.length,30);assert.equal(data.length,64);
      const o={regs,data};
      if(mode){o.status=lines[i++];o.bytes=Buffer.from(lines[i++]??'','hex');assert.equal(o.bytes.length,length);}
      observations.push(o);
    }
    assert.ok(observations.length);return {...observations[0],observations,steps};
  }finally{rmSync(dir,{recursive:true,force:true});}
}
