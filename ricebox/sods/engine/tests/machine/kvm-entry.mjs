// Optional Linux hardware oracle. The caller provides the independently compiled
// public KVM witness and windows.S fixture; neither participates in Wasm execution.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {pathToFileURL} from 'node:url';
const {openMachine}=await import(pathToFileURL(process.env.MACHINE_ADAPTER));
const {fixture}=await import(pathToFileURL(process.env.MACHINE_FIXTURES));
const create=await openMachine(readFileSync(process.env.MACHINE_CPU));
const f=fixture('windows');
const dir=mkdtempSync(join(tmpdir(),'sods-entry-kvm-'));
let observations=0;
try {
  // Enter the real public assembled guest at mode-appropriate labels; do not
  // skip or emulate the public prologue invisibly. That prologue needs LGDT.
  const data=0x18000, extra=0x1b000;
  f.ram.set([0xb8,255,255,255,255,0x40,0x75,2,0x74,2,0x0f,0x0b,0x48,0xa3,0,0x80,1,0,
             0xb8,1,0,0,0,0xa1,0,0x80,1,0,0xf4],extra);
  const path=join(dir,'ram'); writeFileSync(path,f.ram);
  for(const [label,entry,mode] of [
    ['STI/MOV',f.syms.sti_mov,'resume'], ['STI/STI',f.syms.sti_sti,'resume'],
    ['STI/CLI',f.syms.sti_cli,'window'], ['32-bit arithmetic/physical RAM',BigInt(extra),'halt']]) {
    const text=execFileSync(process.env.MACHINE_KVM,[path,entry.toString(16),'25',mode,'18000','4'],{encoding:'utf8',timeout:3000});
    const lines=text.trim().split('\n'); assert.equal(lines.length%4,0);
    const cpu=create({ram:f.ram,frames:f.ram.length/4096,physicalBits:39,entry,bootArgument:37});
    for(let i=0;i<lines.length;i+=4){
      const status=lines[i+2]; const r=await cpu.run({maxUnits:64,untilInterruptible:mode!=='halt' && i===0});
      const actual=[...Array.from({length:16},(_,j)=>cpu.readGpr(j)),r.ip,cpu.readFlags(),
                    ...[0,2,3,4,8].map(j=>cpu.control(j)),cpu.segment(1,0),BigInt(cpu.mode()===64),
                    cpu.table(0,0),cpu.table(0,1),cpu.table(1,0),cpu.table(1,1),cpu.segment(4,1)];
      const hw=lines[i].split(' ').map(x=>BigInt('0x'+x)); assert.equal(r.status,status,label); assert.deepEqual(actual,hw,label);
      const mem=Buffer.from([0,1,2,3].map(n=>cpu.physical8(BigInt(data+n)))).toString('hex');
      assert.equal(mem,lines[i+3],label); observations++;
      console.log(label,status,'ip='+r.ip.toString(16),'ebx='+actual[3],'flags='+actual[17].toString(16),'ram='+mem);
    }
  }
} finally { rmSync(dir,{recursive:true,force:true}); }
assert.equal(observations,6);
console.log('KVM observations: '+observations+'; all 30 reported architectural fields + 4 guest bytes each');
