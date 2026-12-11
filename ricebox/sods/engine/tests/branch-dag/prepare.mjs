import assert from 'node:assert/strict';
import {open} from '../../../src/engine.mjs';
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {assemble,instantiate,report16} from '../support.mjs';
import {hotFixtures} from './fixtures.mjs';
const files=[process.env.BASE,process.env.NEXT],mods=await Promise.all(files.map(f=>open(readFileSync(f))));
const d=process.env.RECEIPTS,fixture=hotFixtures(report16),now=()=>process.hrtime.bigint();
for(const k of Object.keys(fixture)){const elf=await assemble(fixture[k]), rs=[];assert.equal(elf.native.status,37);
 for(let i=0;i<2;i++){const eng=instantiate(mods[i],(_,b)=>b.length);eng.load(elf.bytes);assert.equal(eng.run(16000).code,6);const art=eng.pendingModule();
  writeFileSync(join(d,k+"."+i+".wasm"),art);rs.push(Number(eng.work().retired));}
 assert.equal(rs[0],rs[1]);
 const rows=[];for(let j=0;j<25;j++){const pair=[];for(let i of j%2?[0,1]:[1,0]){
  const eng=instantiate(mods[i],(_,b)=>b.length);eng.load(elf.bytes);assert.equal(eng.run(rs[i]-1).code,0);
  let t=now();const st=eng.run(1),dt=Number(now()-t);assert.equal(st.code,6);pair[i]=dt;
 } if(j>=3)rows.push(pair);}
 console.log(JSON.stringify({key:k,elf:createHash('sha256').update(elf.bytes).digest('hex'),promotionRetired:rs[0],rows}));}
