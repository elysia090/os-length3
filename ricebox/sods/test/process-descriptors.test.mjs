import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,guest,halt,translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";

const good="mov $37,%edi; "+halt;
const mov=(v,r)=>`movabs $0x${BigInt.asUintN(64,BigInt(v)).toString(16)},%${r}`;
const sys=(nr,fd,arg=0,val=0)=>`${mov(fd,"rdi")}; ${mov(arg,"rsi")}; ${mov(val,"rdx")}; ${mov(nr,"rax")}; syscall`;
const write=(fd,label,n)=>`${mov(fd,"rdi")}; lea ${label}(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const python=`import sys,subprocess,resource
resource.setrlimit(resource.RLIMIT_NOFILE,(64,64))
p=subprocess.run([sys.argv[1]],input=b'',stdout=subprocess.PIPE,stderr=subprocess.PIPE)
sys.stdout.buffer.write(p.stdout);sys.stderr.buffer.write(p.stderr);sys.exit(p.returncode)`;
function native(f) {
  const n=spawnSync("python3",["-c",python,f.file],{timeout:2000});assert.ifError(n.error);assert.equal(n.signal,null);return n;
}
async function pipes(f) {
  const n=native(f),out=[[],[]],calls=[];assert.equal(n.status,37);
  assert.equal(await run(translate(f.elf),(channel,data)=>{
    assert.ok(channel===1||channel===2);const v=Buffer.from(data);out[channel-1].push(v);calls.push([channel,v]);return v.length;
  }),37);
  assert.deepEqual(Buffer.concat(out[0]),n.stdout);assert.deepEqual(Buffer.concat(out[1]),n.stderr);
  return {out:[n.stdout,n.stderr],calls};
}

test("one descriptor table handles access modes, FD flags, dup2 overwrite/no-op, saved stdout and close",async()=>{
  const cmds=[],expected=[];const save=(code,v)=>{cmds.push(code+"; mov %rax,log+"+8*expected.length+"(%rip)");expected.push(BigInt(v));};
  const fc=(fd,c,v=0)=>sys(72,fd,c,v),dup=(old,fd)=>sys(33,old,fd),close=fd=>sys(3,fd);
  save(fc(0,3),0);save(fc(1,3),1);save(fc(2,3),1);save(sys(0x100000048n,0x100000001n,0x100000003n),1);
  save(fc(1,1030,0x10000000an),10);save(fc(10,1),1);save(fc(1,1),0);
  save(fc(1,2,-1),0);save(dup(1,1),1);save(fc(1,1),1);save(fc(10,2,0),0);save(fc(10,1),0);save(fc(1,1),1);
  cmds.push(write(1,"chars",1));save(dup(2,1),1);save(fc(1,1),0);save(fc(1,3),1);
  cmds.push(write(1,"chars+1",1),write(2,"chars+2",1),write(10,"chars+3",1));
  save(dup(0xffffffff,1),-9);cmds.push(write(1,"chars+4",1));save(dup(10,1),1);save(close(10),0);
  save(close(10),-9);save(fc(10,3),-9);save(dup(10,10),-9);save(dup(1,64),-9);save(fc(1,0,-1),-22);
  save(sys(1,0,0,0),-9);save(sys(1,10,0,0),-9);save(sys(1,257,0,0),-9);save(dup(0,7),7);
  save(fc(7,3),0);save(sys(1,7,0,0),-9);save(close(7),0);cmds.push(write(1,"chars+5",1));
  cmds.push(write(1,"log",8*expected.length),good);
  const f=assemble(guest(cmds.join("\n"),'.data\nchars:.ascii "ABCDEF"\n.balign 8\nlog:.space '+8*expected.length));
  const {out,calls}=await pipes(f);assert.equal(out[0].subarray(0,3).toString(),"ADF");assert.equal(out[1].toString(),"BCE");
  assert.deepEqual(calls.slice(0,6).map(([fd,b])=>[fd,b.toString()]),[[1,"A"],[2,"B"],[2,"C"],[1,"D"],[2,"E"],[1,"F"]]);
  assert.deepEqual(expected.map((_,i)=>out[0].readBigInt64LE(3+8*i)),expected);
});

test("lowest free descriptor: exact high slot, exhaustion vs invalid floor, and a hole below or at the floor",async()=>{
  const q=(fd,cmd,v)=>sys(72,fd,cmd,v);
  const check=(s,x)=>s+"; cmp $"+x+",%rax; jne bad";
  const f=assemble(guest(`mov $3,%r12d
    fill: ${q(1,0,0)}; cmp %r12,%rax; jne bad; inc %r12d; cmp $64,%r12d; jne fill
    ${check(q(1,0,0),-24)}; ${check(q(2,1030,63),-24)}; ${check(q(1,0,64),-22)}; ${check(q(255,0,64),-9)}
    ${check(sys(33,2,63),63)}; ${write(63,"z",1)}; ${check(sys(3,20),0)}; ${check(q(1,0,21),-24)}
    ${check(q(1,1030,20),20)}; ${check(q(20,1,0),1)}; ${check(sys(3,63),0)}
    ${check(q(1,0,63),63)}; ${check(q(63,1,0),0)}; ${write(63,"s",1)}; ${good}
    bad: mov $99,%edi; ${halt}`,'.data\nz:.ascii "Z"\ns:.ascii "S"'));
  const {out}=await pipes(f);assert.equal(out[0].toString(),"S");assert.equal(out[1].toString(),"Z");
});

test("reentrant instances of the same compiled module have independent handles, flags and outputs",async()=>{
  const f=assemble(guest(`mov 8(%rsp),%r10; movzbl (%r10),%eax; cmp $65,%eax; jne b
    ${sys(33,2,1)}; ${sys(72,1,2,1)}; ${write(1,"a",1)}; ${sys(72,1,1)}; cmp $1,%rax; jne bad
    ${write(1,"a",1)}; ${good}
    b: ${sys(72,1,1)}; test %rax,%rax; jne bad; ${write(1,"btxt",1)}; ${sys(3,2)}; ${good}
    bad: mov $99,%edi; ${halt}`,'.data\na:.ascii "A"\nbtxt:.ascii "B"'));
  const m=await translate(f.elf).module(),events=[];let bStarted=false;
  const start=(e,letter)=>{const off=e.strings(2);new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);new Uint8Array(e.memory.buffer,off,2).set([letter,0]);return e.run(1,0,2,0n,0n);};
  const make=cb=>new WebAssembly.Instance(m,{io:{write:cb}}).exports;
  const b=make((channel,off,n)=>{events.push([channel,Buffer.from(b.memory.buffer,off,n).toString()]);return n;});
  const a=make((channel,off,n)=>{events.push([channel,Buffer.from(a.memory.buffer,off,n).toString()]);if(!bStarted){bStarted=true;assert.equal(start(b,66),37);}return n;});
  assert.equal(start(a,65),37);assert.deepEqual(events,[[2,"A"],[1,"B"],[2,"A"]]);
});

test("unsupported control commands cannot fake changing a valid stream; a missing descriptor is EBADF first",async()=>{
  for(const [fd,select] of [[1,1],[1,0],[19,1]]) {
    const f=assemble(guest(`mov $${select},%r12d; test %r12d,%r12d; je done
      ${sys(72,fd,4,0x800)}; cmp $-9,%rax; jne bad
      done: ${good}; bad: mov $99,%edi; ${halt}`));
    const img=translate(f.elf);
    if(fd===1&&select)await assert.rejects(run(img,()=>assert.fail()),WebAssembly.RuntimeError);
    else assert.equal(await run(img,()=>assert.fail()),37);
  }
});

test("slot identity, not stream identity or original slot number, decides duplication and writes",async()=>{
  const check=(a,x)=>a+"; cmp $"+x+",%rax; jne bad";
  const f=assemble(guest(`
    ${check(sys(72,1,1030,40),40)}; ${check(sys(33,40,40),40)}; ${check(sys(72,40,1),1)}
    ${check(sys(33,1,40),40)}; ${check(sys(72,40,1),0)}
    ${check(sys(3,0),0)}; ${check(sys(72,1,0,0),0)}; ${check(write(0,"tag",1),1)}
    ${good}; bad: mov $99,%edi; ${halt}`,'.data\ntag:.ascii "f"'));
  const {calls}=await pipes(f);assert.deepEqual(calls.map(([fd,b])=>[fd,b.toString()]),[[1,"f"]]);
});
