import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {assemble,instantiate,module,report16} from '../support.mjs';
import {hotFixtures} from './fixtures.mjs';
const sha=b=>createHash('sha256').update(b).digest('hex');
const fixtures=hotFixtures(report16), members={};
const dir=await mkdtemp(join(tmpdir(),'sods-dag-offsets-'));try{
for(const [k,source] of Object.entries(fixtures)){
 const elf=await assemble(source);assert.equal(elf.native.status,37);const f=join(dir,k);
 await writeFile(f,elf.bytes);const text=execFileSync('objdump',['-d','--no-show-raw-insn',f],{encoding:'utf8'});const pcs=[...text.matchAll(/^\s*([0-9a-f]+):\s+\S+/gm)].map(m=>m[1]);
 members[k]={elf,pcs};console.log(k,'ELF',sha(elf.bytes),'guest-op-addresses',pcs.join(','),'output',elf.native.stdout.toString('hex'));}
}finally{await rm(dir,{recursive:true,force:true});}
const a=members.branchLoad,b=members.registerSamePc;assert.deepEqual(a.pcs,b.pcs);assert.deepEqual(a.elf.native.stdout,b.elf.native.stdout);
assert.notDeepEqual(a.pcs,members.branchReg.pcs,'historical register fixture shares structure, not identical layout');
for(const compile of [false,true]){for(let B=0;B<=48;B++){
 const owners=[a,b].map(z=>{const r=instantiate(module,(_,b)=>b.length);r.load(z.elf.bytes);return r;});
 for(const r of owners){assert.equal(r.run(16000).code,6);if(compile)assert.equal(await r.compilePending(),true);}
 const [x,y]=owners.map(r=>r.run(B));assert.equal(x.code,y.code);assert.equal(x.pc,y.pc);assert.equal(x.flags,y.flags);
 assert.equal(owners[0].work().retired,owners[1].work().retired);for(let i=0;i<16;i++)if(i!==6)assert.equal(owners[0].register(i),owners[1].register(i));
 // RSI intentionally starts at &datum in the original and at integer 3 in the control.
}}
console.log("same-PC pair: native output, every static instruction address, and 98 scalar/compiled prefix pairs agree (RSI intentionally different)");
