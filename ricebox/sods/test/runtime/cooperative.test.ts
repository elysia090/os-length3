import type {OutputSink, RunOptions} from '../../src/sdk/contracts.ts';
import {mockInstance,wasmNumber,wasmWord} from './startup-observation.ts';

type Write = [fd: number, bytes: number[]];
type Launch = (write: OutputSink, options?: RunOptions) => Promise<number>;
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect,run} from '../../src/sdk/index.ts';
import {assemble,module,instantiate} from './support.ts';
import {translate} from './native-oracle.ts';

const program=`mov $0x12345678,%r12d
mov $1,%eax; mov $1,%edi; lea first(%rip),%rsi; mov $3,%edx; stc; syscall
first_done: inc %r12; mov $1,%eax; mov $2,%edi; lea second(%rip),%rsi; mov $2,%edx; syscall
mov $60,%eax; mov $37,%edi; syscall
.data
first: .ascii "ABC"
second: .ascii "DE"`;

test('cooperative I/O commits exactly one syscall before a task turn, without changing the synchronous CPU path',async()=>{
  const f=await assemble(program);
  assert.equal(f.native.status,37);assert.equal(f.native.stdout.toString(),'ABC');assert.equal(f.native.stderr.toString(),'DE');
  for(const result of [3,1,0,-4096,-2147483648]){
    const offered: Write[]=[],reference: Write[]=[];
    const paused=instantiate(module,(fd,b)=>{offered.push([fd,[...b]]);return result;});
    const direct=instantiate(module,(fd,b)=>{reference.push([fd,[...b]]);return result;});
    for(const engine of [paused,direct])engine.load(f.bytes);
    const before=paused.context();
    assert.equal(paused.run(0,true).code,0);assert.deepEqual(paused.context(),before);assert.deepEqual(offered,[]);
    const stop=paused.run(8192,true);
    assert.equal(stop.code,0);assert.equal(stop.pc,f.symbols.get('first_done'));
    assert.deepEqual(offered,[[1,[65,66,67]]]);
    assert.equal(paused.register(0),BigInt.asUintN(64,BigInt(result)));
    assert.equal(paused.register(12),0x12345678n);
    const retired=paused.work().retired;assert.equal(retired,7n);
    assert.equal(direct.run(Number(retired)).code,0);
    assert.deepEqual(paused.context(),direct.context());assert.deepEqual(offered,reference);
    assert.deepEqual(paused.work(),direct.work());
  }
  const bytes: Write[]=[],sync=instantiate(module,(fd,b)=>{bytes.push([fd,[...b]]);return b.length;});sync.load(f.bytes);
  assert.deepEqual(sync.run(8192).exit,37);assert.deepEqual(bytes,[[1,[65,66,67]],[2,[68,69]]]);
});

test('public asynchronous run gives a real owner MessagePort turn between committed output and the next instruction stream',async()=>{
  const f=await assemble(program),image=translate(f.bytes);
  await image.module();
  const direct=await openDirect(module);
  const launchers: Launch[]=[(write,opts)=>run(image,write,opts),(write,opts)=>direct(f.bytes,write,opts)];
  await Promise.all(launchers.map(async (launch,owner)=>{
    const channel=new MessageChannel();let delivered=false;
    channel.port1.onmessage=({data})=>{assert.equal(data,owner);delivered=true;};
    const output: Write[]=[];
    try {
      const status=await launch((fd,b)=>{
        if(output.length===0){assert.equal(delivered,false);channel.port2.postMessage(owner);}
        else assert.equal(delivered,true,'not merely a microtask checkpoint');
        output.push([fd,[...b]]);return b.length;
      },{argv:['guest'],randomBytes:new Uint8Array(16)});
      assert.equal(status,37);assert.deepEqual(output,[[1,[65,66,67]],[2,[68,69]]]);
    } finally {channel.port1.close();channel.port2.close();}
  }));
});


test('adaptive work grants debit translation requests until a real task turn',async t=>{
  const laps=200;
  const body=Array.from({length:4},(_,i)=>`mov $${laps},%ebx; lap${i}: mov target${i}(%rip),%r12; call *%r12; dec %ebx; jnz lap${i}`).join('\n');
  const functions=Array.from({length:4},(_,i)=>`work${i}: .rept 3000; nop; .endr; ret`).join('\n');
  const pointers=Array.from({length:4},(_,i)=>`target${i}: .quad work${i}`).join('\n');
  const f=await assemble(`${body}\nmov $60,%eax; mov $37,%edi; syscall\n${functions}\n.data\n${pointers}`);
  assert.equal(f.native.status,37);assert.equal(f.native.signal,null);
  const image=translate(f.bytes);await image.module();
  const NativeChannel=globalThis.MessageChannel;
  let remaining: number | undefined,turns=0,continued=0;
  const runs: {budget: number; used: number; code: number}[]=[];
  const instanceHook=mockInstance(t,(_module,_imports,instantiate)=>{
    const instance=instantiate(),e=instance.exports;
    if(!e.sods_run_cooperative)return instance;
    const exports={...e,sods_run_cooperative(budget: number){
      assert.ok(Number.isInteger(budget) && budget > 0 && budget <= 0xffff_ffff);
      if(remaining !== undefined && remaining>0){assert.equal(budget,remaining,'a translation request keeps its residual grant');++continued;}
      const before=BigInt.asUintN(64,wasmWord(e,'sods_work',10));
      const code=wasmNumber(e,'sods_run_cooperative',budget);
      const used=Number(BigInt.asUintN(64,wasmWord(e,'sods_work',10))-before);
      assert.ok(used>=0&&used<=budget);remaining=budget-used;runs.push({budget,used,code});return code;
    }};
    return new Proxy(instance,{get(target,key){return key==='exports'?exports:Reflect.get(target,key,target);}});
  });
  const channelHook=t.mock.method(globalThis,'MessageChannel',function(){
    const channel=new NativeChannel(),post=channel.port2.postMessage;
    channel.port2.postMessage=(...args: [unknown, (Transferable[] | StructuredSerializeOptions)?])=>{
      ++turns;remaining=undefined;Reflect.apply(post,channel.port2,args);
    };
    return channel;
  });
  // Node takes its task turn through setImmediate; a browser through a port.
  const NativeImmediate=globalThis.setImmediate;
  const immediateHook=t.mock.method(globalThis,'setImmediate',(task: () => void)=>{
    ++turns;remaining=undefined;return NativeImmediate(task);
  });
  try {
    assert.equal(await run(image,()=>assert.fail('unexpected output'),{randomBytes:new Uint8Array(16)}),37);
  } finally {instanceHook.mock.restore();channelHook.mock.restore();immediateHook.mock.restore();}
  assert.ok(turns>=1);assert.ok(runs.filter(r=>r.code===6&&r.used>0).length>=2);
  assert.ok(continued>0 || turns>1,'a residual grant is used or a real task turn intervenes');
  assert.ok(new Set(runs.map(r=>r.budget)).size>1,'the SDK does not apply one fixed work quantum');
  assert.equal(runs.reduce((n,r)=>n+r.used,0),4*(1+laps*(3000+5))+3);
});
