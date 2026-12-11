import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {open} from "../../../src/engine.mjs";
import {assemble,instantiate,report16} from "../support.mjs";
import {hotFixtures} from "./fixtures.mjs";
const fixture=hotFixtures(report16);
const sha=b=>createHash("sha256").update(b).digest("hex"), now=()=>process.hrtime.bigint(), ns=a=>Number(now()-a);
const cpath=[process.env.BASE,process.env.NEXT];const modules=await Promise.all(cpath.map(path=>open(readFileSync(path))));
const shaMod=cpath.map(path=>sha(readFileSync(path)));
const keys=process.env.KEYS?.split(",")||Object.keys(fixture);const rId=+process.env.RID;if(!(rId%2))keys.reverse();
const result=[];
for(const key of keys){
 const elf=await assemble(fixture[key]);assert.equal(elf.native.status,37);
 const ports=modules.map(m=>{const out=[];const r=instantiate(m,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length});r.load(elf.bytes);return {r,out};});
 const order=rId%2?[0,1]:[1,0],generated=[];
 for(const k of order){const {r}=ports[k];assert.equal(r.run(8500).code,6);const bytes=r.pendingModule();generated[k]={bytes:bytes.length,sha:sha(bytes)};assert.equal(await r.compilePending(),true);}
 for(let w=0;w<5;w++)for(const k of (w%2?[...order].reverse():order))assert.equal(ports[k].r.run(1e6).code,0);
 let rows=[];
 for(let n=0;n<14;n++){
    const trace=[];const dir=(n+(rId%2))%2?[0,1]:[1,0];for(const k of dir){
      const r=ports[k].r,a=r.work(),t=now(),s=r.run(1e6),dt=ns(t),b=r.work();assert.equal(s.code,0);assert.equal(b.retired-a.retired,1000000n);
      for(const field of ["regionBuilds","regionRequests","regionBindings"])assert.equal(b[field],a[field]);trace[k]={ns:dt,tier1:Number(b.tier1Retired-a.tier1Retired),pc:String(s.pc),flags:String(s.flags),g0:String(r.register(0))};
    }assert.equal(trace[0].pc,trace[1].pc);assert.equal(trace[0].flags,trace[1].flags);assert.equal(trace[0].g0,trace[1].g0);rows.push(trace);
 }
 for(const k of order){const {r,out}=ports[k];let s;for(let i=0;i<100;i++){s=r.run(1e6);if(s.code===1)break;if(s.code===6)await r.compilePending();else assert.equal(s.code,0);}assert.equal(s.exit,37);assert.deepEqual(Buffer.concat(out),elf.native.stdout);}
 result.push({key,generated,rows});
}
console.log(JSON.stringify({node:process.version,v8:process.versions.v8,sha:shaMod,rId,result}));
