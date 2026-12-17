import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";

const exit="mov $37,%edi; "+halt, u=x=>BigInt.asUintN(64,BigInt(x)), bits=0xfffffffffffbfeffn;
const arg=(v,r)=>typeof v==="string"?`lea ${v}(%rip),%${r}`:`movabs $${v},%${r}`;
const act=(nr,input,output,size=8)=>`${arg(nr,"rdi")}; ${arg(input,"rsi")}; ${arg(output,"rdx")}; ${arg(size,"r10")}; movabs $0x10000000d,%rax; syscall`;
const put=(p,n)=>`mov $1,%eax; mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const signed=".quad 0xdead800000000123,0xffffffffffffffff,0x1122334455667788,0xffffffffffffffff";
const bare=".quad 1,0,0x8877665544332211,0x8000000000040100";
const A=[0xdead800000000123n,0xdc000807n,0x1122334455667788n,bits],B=[1n,0n,0x8877665544332211n,0x8000000000000000n],Z=[0n,0n,0n,0n];
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(8*i));
const encoded=a=>{const b=Buffer.alloc(8*a.length);a.forEach((v,i)=>b.writeBigUInt64LE(v,8*i));return b;};

test("raw LP64 signal dispositions validate size/input/signum in order and keep separate normalized 32-byte records",async()=>{
  const cases=[[10,"zero",0],[0x10000000an,"all","old"],[10,0,"installed"],[10,"plain","previous"],[10,0,"gotplain"],
    [64,"all",0],[64,0,"sig64"],[9,0,"kill0"],[19,0,"stop0"],[9,"zero",0],[19,"zero",0],
    [0,1,0],[65,"zero",0],[65,1,0,0x100000008n],[10,"all",0x100406000n],[10,0,"afterfault"],[0,0,0],[-1,0,0],[64,0,0]];
  const slots=["old","installed","previous","gotplain","sig64","kill0","stop0","afterfault"];
  const f=assemble(guest(cases.map((v,i)=>act(...v)+`; mov %rax,ret+${i*8}(%rip)`).join("\n")+
    "\n"+put("ret",8*cases.length+32*slots.length)+"; "+exit,
    `.data\nret:.zero ${8*cases.length}\n${slots.map(s=>s+":.fill 32,1,0x5a").join("\n")}
     zero:.zero 32\nall: ${signed}\nplain: ${bare}`));
  const a=await compare(f);assert.equal(a.status,37);
  assert.deepEqual(words(Buffer.concat(a.output[0])),[...([0,0,0,0,0,0,0,0,0,-22,-22,-14,-22,-22,-14,0,-22,-22,0].map(u)),
    ...Z,...A,...A,...B,...A,...Z,...Z,...A]);
});

test("overlapping act and oldact use the full pre-call input and the previous disposition",async()=>{
  for(const overlap of [0,3,27]){
    const f=assemble(guest(`${act(12,"all",0)}; ${act(12,"over",`over+${overlap}`)}; mov %rax,ret(%rip)
      ${act(12,0,"after")}; ${put("ret",40)}; ${put("over",64)}; ${exit}`,
      `.data\nret:.quad -1\nafter:.zero 32\nall:${signed}\nover:${bare}\n.fill 32,1,0x5a`));
    const a=await compare(f),out=Buffer.concat(a.output[0]);assert.equal(a.status,37);
    assert.deepEqual(words(out.subarray(0,40)),[0n,...B]);
    const want=Buffer.concat([encoded([1n,0n,0x8877665544332211n,0x8000000000040100n]),Buffer.alloc(32,0x5a)]);
    encoded(A).copy(want,overlap);assert.deepEqual(out.subarray(40),want);
  }
});

const edgeMap=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
 SECTIONS { . = 0x402000; .text : { *(.text) } :t . = 0x406000; .data : { *(.data) . = ALIGN(4096); *(.edge) } :d }`;
test("a short input leaves the row and oldact untouched; a short output exposes only its prefix after installing the new row",async()=>{
  const ns=[1,7,8,13,16,23,24,31,32],body=[];
  for(const n of ns)body.push(`movabs $0x5a5a5a5a5a5a5a5a,%r8; ${[8,16,24,32].map(k=>`mov %r8,edge-${k}(%rip); mov %r8,draft+${32-k}(%rip)`).join("; ")}
    ${act(10,"all",0)}; ${act(10,`edge-${n}`,"draft")}; mov %rax,status(%rip); ${act(10,0,"first")}
    ${act(10,"all",0)}; ${act(10,"plain",`edge-${n}`)}; mov %rax,status+8(%rip); ${act(10,0,"last")}
    ${put("status",112)}; ${put("edge-32",32)}`);
  const f=assemble(guest(body.join("\n")+"\n"+exit,`.data\nstatus:.zero 16\nfirst:.zero 32\nlast:.zero 32\ndraft:.zero 32
    all: ${signed}\nplain: ${bare}\n.section .edge,"aw"\n.balign 4096\n.zero 4096\nedge:`),edgeMap);
  const a=await compare(f),out=Buffer.concat(a.output[0]);assert.equal(a.status,37);assert.equal(out.length,ns.length*144);
  for(const [i,n] of ns.entries()){
    const pos=i*144,rc=n===32?0n:u(-14),c=0x5a5a5a5a5a5a5a5an,permitted=Buffer.alloc(32,0x5a);
    encoded(A).copy(permitted,32-n,0,n);
    assert.deepEqual(words(out.subarray(pos,pos+112)),[rc,rc,...(n===32?[c,c&0xdc000807n,c,c&bits]:A),...B,...(n===32?A:[c,c,c,c])]);
    assert.deepEqual(out.subarray(pos+112,pos+144),permitted);
  }
});

test("one module gives nested processes independent fresh disposition tables without growing memory",async()=>{
  const f=assemble(guest(`mov 8(%rsp),%r8; movzbl (%r8),%r8d; mov %r8,new(%rip); ${act(12,"new","old")}
    ${put("mark",1)}; ${act(12,0,"now")}; ${put("old",64)}; ${exit}`,
    ".data\nmark:.byte 42\nnew:.zero 32\nold:.fill 32,1,0x5a\nnow:.fill 32,1,0x5a"));
  const m=await WebAssembly.compile(translate(f.elf).bytes);
  function prepare(name,onMark){
    let seen=[];const e=new WebAssembly.Instance(m,{io:{write(_fd,p,len){
      seen.push(Buffer.from(new Uint8Array(e.memory.buffer,p,len)));if(len===1)onMark();return len;}}}).exports;
    const size=e.memory.buffer.byteLength;new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);
    new Uint8Array(e.memory.buffer)[e.strings(2)]=name.charCodeAt(0);
    return {seen,start:()=>{assert.equal(startWitness(e,1,0,2),37);assert.equal(e.memory.buffer.byteLength,size);}};
  }
  const b=prepare("B",()=>{}),a=prepare("A",b.start);a.start();
  for(const [name,p] of [["A",a],["B",b]]){
    const n=spawnSync(f.file,[],{argv0:name,timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
    assert.deepEqual(words(n.stdout.subarray(33)),[BigInt(name.charCodeAt(0)),0n,0n,0n]); // host input is not our initial disposition
    assert.deepEqual(words(Buffer.concat(p.seen).subarray(1)),[...Z,BigInt(name.charCodeAt(0)),0n,0n,0n]);
  }
});

test("a cold fragment uses the same process disposition table, and the warm revisit compiles nothing",async()=>{
  const f=assemble(guest(`${act(10,"all",0)}; mov $2,%r15d
    again: call *where(%rip); dec %r15d; jne again; ${act(10,0,"last")}; ${put("last",32)}; ${exit}
    helper: ${act(10,"plain","old")}; ${put("old",32)}; ret`,
    `.data\nwhere:.quad helper\nall:${signed}\nplain:${bare}\nold:.zero 32\nlast:.zero 32`));
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  const image=translate(f.elf),chunks=[],snapshot=[];
  assert.equal(await run(image,(_fd,b)=>{chunks.push(Buffer.from(b));snapshot.push({...image.work});return b.length;}),37);
  assert.deepEqual(Buffer.concat(chunks),n.stdout);assert.deepEqual(words(n.stdout),[...A,...B,...B]);
  assert.ok(snapshot[0].compiled>=1);assert.equal(snapshot[1].compiled,snapshot[0].compiled);
  assert.equal(snapshot[1].decoded,snapshot[0].decoded);
});

test("signals 32 and 64 retain different records even though their slot numbers share the low five bits",async()=>{
  const f=assemble(guest(`${act(32,"all",0)}; ${act(64,"plain",0)}; ${act(32,0,"r32")}; ${act(64,0,"r64")}
    ${put("r32",64)}; ${exit}`,`.data\nall:${signed}\nplain:${bare}\nr32:.zero 32\nr64:.zero 32`));
  const a=await compare(f);assert.equal(a.status,37);assert.deepEqual(words(Buffer.concat(a.output[0])),[...A,...B]);
});
