import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {createHash} from "node:crypto";
import {readFileSync,mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {fileURLToPath} from "node:url";
import test from "node:test";
import {attach} from "../../../src/engine.mjs";

const digest=x=>createHash("sha256").update(x).digest("hex");
const directory=process.env.SODS_REP_FIXTURES||mkdtempSync(join(tmpdir(),"sods-rep-"));
const compiler=new WebAssembly.Module(readFileSync(process.env.SODS_WASM));
function load(elf) {
    let e; const chunks=[];
    const i=new WebAssembly.Instance(compiler,{io:{write(fd,addr,len) {
        assert.equal(fd,1);
        chunks.push(Buffer.from(new Uint8Array(e.memory.buffer,addr>>>0,len>>>0)));return len;
    }}});
    e=i.exports;const r=attach(e);r.load(elf);
    return {e,r,chunks};
}
function runTo(r,pc) {
    for(let i=0;i<128;i++) {
        if(Number(r.context().pc)===pc)return;
        const x=r.run(1);assert.equal(x.code,0);
    }
    assert.fail("did not reach the guest REP");
}
function matches(r,e,base,oracle) {
    const st=r.context();
    assert.deepEqual([Number(st.pc),Number(st.gpr[1]),Number(st.gpr[6]),
        Number(st.gpr[7]),Number(st.fsBase),Number(st.rflags&0xc5n),Boolean(st.rflags&0x400n)],
      [oracle.pc,oracle.cx,oracle.si,oracle.di,oracle.fs,oracle.flags,oracle.df]);
    assert.equal(digest(Buffer.from(e.memory.buffer,base,4096)),oracle.ram);
}
test("resident REP agrees with real Linux instruction boundaries and RAM",()=>{
  try {
    execFileSync("python3",[fileURLToPath(new URL("native.py",import.meta.url)),directory],{stdio:"inherit"});
    const report=[];
    for(const f of JSON.parse(readFileSync(join(directory,"native.json")))){
      const elf=readFileSync(join(directory,f.case)), marker=Buffer.from(f.marker,"hex");
      const last=f.states.length-1;
      const cuts=[...new Set([0,1,2,3,5,7,8,Math.floor(last/2),last-1,last]
             .filter(x=>x>=0&&x<=last))].sort((a,b)=>a-b);
      let witnessed=0;
      for(const points of [cuts,[0,last]]) {
        const {r,e,chunks}=load(elf);runTo(r,f.states[0].pc);
        // The program mutates this unique marker before REP, distinguishing
        // the live guest frame from the immutable ELF input. No test ABI/export.
        const linear=Buffer.from(e.memory.buffer), ix=linear.indexOf(marker);
        assert.ok(ix>=1600,`missing live backing marker: ${f.case}`);
        assert.equal(linear.indexOf(marker,ix+1),-1,"ambiguous live-frame marker");
        const frame=ix-1600;
        const initial=r.work();let prev=0;
        for(const at of points) {
          const result=r.run(at-prev);
          assert.equal(result.code,0);matches(r,e,frame,f.states[at]);
          const retired=(at===last&&f.fault===null&&at>0)?1n:0n;
          assert.equal(r.work().retired-initial.retired,retired);
          assert.equal(r.work().units-initial.units,BigInt(at));prev=at;++witnessed;
        }
        const lookups=r.work().placementHits-initial.placementHits;
        if(points.length===2 && last>1 && f.case!=="next-page" &&
           !f.case.includes("executable-page") && !f.case.includes("wrap"))assert.ok(lookups<=1n,`still looking up per element: ${lookups}`);
        if(points.length===2 && f.case.includes("executable-page"))assert.equal(lookups,BigInt(last-1));
        if(f.fault) {
          const at=r.run(1);assert.equal(at.code,2);assert.equal(Number(at.fault),f.fault.addr);
          const st=r.context();assert.deepEqual([Number(st.pc),Number(st.gpr[1]),Number(st.gpr[6]),Number(st.gpr[7])],
                                                [f.fault.pc,f.fault.cx,f.fault.si,f.fault.di]);
          assert.equal(digest(Buffer.from(e.memory.buffer,frame,4096)),f.fault.ram);
          assert.equal(r.work().units-initial.units,BigInt(last+1));assert.equal(r.work().retired-initial.retired,0n);
        }else{
          for(let i=0;i<100;i++){
            const o=r.run(8192);if(o.code===1){assert.equal(o.exit,37);break}
            assert.equal(o.code,0);if(i===99)assert.fail("normal exit not reached");
          }
          assert.equal(digest(Buffer.concat(chunks)),f.states.at(-1).ram);
        }
      }
      // A fresh owner requests each nonzero first allowance in one go; this
      // exercises a different clipping point in the optimized path for every cut.
      let allFirstCuts=0;
      for(let p=0;p<=last;p++) {
        const {r,e}=load(elf);runTo(r,f.states[0].pc);
        const linear=Buffer.from(e.memory.buffer),ix=linear.indexOf(marker);
        assert.ok(ix>=1600);assert.equal(linear.indexOf(marker,ix+1),-1);
        const before=r.work();assert.equal(r.run(p).code,0);
        matches(r,e,ix-1600,f.states[p]);
        assert.equal(r.work().units-before.units,BigInt(p));
        assert.equal(r.work().retired-before.retired,(p>0&&p===last&&!f.fault)?1n:0n);
        ++allFirstCuts;
      }
      report.push({case:f.case,linuxStates:f.states.length,allFirstCuts,matchedSliceEnds:witnessed,tailFault:f.fault?.addr??null});
    }
    console.log(JSON.stringify(report));
  } finally {if(!process.env.SODS_REP_FIXTURES)rmSync(directory,{recursive:true,force:true});}
});
