import test from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,rmSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {A,B,IP,readCases,bCase,faultCases,external,rawImage} from './pages.mjs';
import {fresh} from './instance.mjs';

test('same physical pages in independent real KVM MOV/exception/MMIO and Wasm; no software substitute',()=>{
  const dir=mkdtempSync(join(tmpdir(),'sods-kvm-'));
  try{
    const query=spawnSync(process.env.KVM_READ,['--profile'],{encoding:'utf8',timeout:3500,killSignal:'SIGKILL'});
    assert.ifError(query.error);assert.equal(query.status,0,query.stderr);
    const profile=query.stdout.trim(),[,bits,oneG]=profile.split(' ').map((v,i)=>i?Number(v):v);
    assert.equal(oneG,1,'this hardware gate requires a real 1GiB-capable x86 vCPU');
    // With all 52 physical address bits implemented, there is no high address
    // bit left reserved in a PTE. Other reserved forms remain applicable.
    const faultsHere=faultCases.filter(([name])=>bits<52 || name!=='reserved-physical-bit');
    const file=join(dir,'physical.bin'),image=rawImage(bits);writeFileSync(file,image);
    let reads=0,faults=0,unbacked=0;
    for(const [root,cases] of [[A,[...readCases,...faultsHere,external]],[B,[bCase]]]){
      const run=spawnSync(process.env.KVM_READ,[file,...[root,IP,...cases.map(c=>c[1])].map(v=>v.toString(16))],
        {encoding:'utf8',timeout:3500,killSignal:'SIGKILL'});
      assert.ifError(run.error);assert.equal(run.status,0,run.stderr);
      const [observedProfile,...answers]=run.stdout.trim().split('\n');assert.equal(observedProfile,profile);
      assert.equal(answers.length,cases.length);
      const m=fresh(bits);m.selectPageRoot(root);
      for(let i=0;i<cases.length;i++){
        const [name,va,expected,value]=cases[i];const [linear,physical,kind,arg,code,cr2]=answers[i].split(' ');
        assert.equal(BigInt('0x'+linear),va,name);
        if(kind==='read'){
          const gpa=BigInt('0x'+physical),observed=parseInt(arg,16);
          assert.equal(gpa,expected,name);assert.equal(observed,value,name);
          assert.equal(m.translateRead(va),gpa,name);assert.equal(m.readLinear8(va),observed,name);reads++;
        }else if(kind==='fault'){
          // KVM_TRANSLATE alone is *not* a canonical-address oracle. The MOV
          // plus its real exception vector/frame is the authority in this arm.
          assert.equal(Number(arg),expected===-2?13:14,name);
          assert.equal(parseInt(code,16),expected===-4?9:0,name);
          if(expected!==-2){assert.equal(physical,'-',name);assert.equal(BigInt('0x'+cr2),va,name);}
          assert.equal(m.translateRead(va),BigInt(expected),name);assert.equal(m.readLinear8(va),expected,name);faults++;
        }else{
          assert.equal(kind,'mmio',name);assert.equal(BigInt('0x'+physical),expected);
          assert.equal(BigInt('0x'+arg),expected);assert.equal(m.translateRead(va),expected);
          assert.equal(m.readLinear8(va),-5);unbacked++;
        }
      }
    }
    assert.deepEqual([reads,faults,unbacked],[readCases.length+1,faultsHere.length,1]);
    console.log(JSON.stringify({hardware:'KVM x86-64: executed MOV/OUT/HLT',physicalBits:bits,ramSha256:createHash('sha256').update(image).digest('hex'),reads,faults,unbacked}));
  }finally{rmSync(dir,{recursive:true,force:true});}
});
