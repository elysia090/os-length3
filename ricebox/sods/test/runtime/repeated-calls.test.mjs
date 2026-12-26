import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {assemble, instantiate} from './support.mjs';
import {imageState} from '../../src/image.mjs';
import {open, run} from '../../src/index.mjs';

const translate = await open(await readFile(process.env.SODS_WASM));
const options = {argv:['guest'], env:[], randomBytes:new Uint8Array(16)};
const exit = 'mov $60,%eax; mov $37,%edi; syscall\n';
function calls(n, body) {
  const numbers = Array.from({length:n}, (_,i)=>i);
  return [numbers.map(i=>'call site'+i).join('\n')+'\n',
    numbers.map(i=>'site'+i+': '+body(i)+'; ret').join('\n')+'\n'];
}

test('a thousand functions that run once each need no translation', async () => {
  const n = 1056;
  const [invoke, bodies] = calls(n, i=>{
    const r = '%r'+(8+i%3);
    const x = 71*i+31;
    return 'mov $'+x+','+r+'; cmp $'+x+','+r+'; jne bad; mov '+r+',data+'+(8*i)+'(%rip)';
  });
  const f = await assemble(invoke+
    'mov $1,%eax; mov $1,%edi; lea data(%rip),%rsi; mov $'+(8*n)+',%edx; syscall\n'+
    exit+bodies+'bad: ud2\n.data\ndata: .space '+(8*n));
  assert.equal(f.native.status,37);
  assert.equal(f.native.stdout.length,n*8);
  const image = translate(f.bytes), chunks = [];
  assert.equal(await run(image,(fd,b)=>{
    assert.equal(fd,1);
    chunks.push(Buffer.from(b));
    return b.length;
  },options),37);
  assert.deepEqual(Buffer.concat(chunks),f.native.stdout);
  assert.equal(image.work.requests,0);
});

test('budget cuts within a learned region keep flags, memory reads and entry rights after eviction',async()=>{
  // Two hot loops call one function. The code between them evicts its decode.
  const laps = 20000;
  const [invoke, bodies] = calls(68,i=>'mov $'+i+',%eax');
  const f = await assemble(invoke+
    'mov $2,%r12d\nagain: mov $'+laps+',%ebx\nlap: call prefix\ndec %ebx\njnz lap\n'+
    '.rept 65536\nnop\n.endr\ndec %r12d\njnz again\n'+exit+bodies+
    'prefix: mov data(%rip),%r9; add $1,%r9; cmp $43,%r9; mov %r9,data(%rip); ret\n.data\ndata: .quad 41');
  assert.equal(f.native.status,37);
  const image = translate(f.bytes), mod = await image.module(), cache=imageState(image).learning;
  const silent = ()=>assert.fail('unexpected output');
  const result = BigInt(41+2*laps);
  async function owner() {
    const p = instantiate(mod,silent,{},cache);
    p.start(options);
    p.linkedEntries();
    return p;
  }
  async function drive(p,stopAt=Infinity){
    const requests=[];
    let stop;
    while(p.executionUnits()<stopAt){
      stop=p.run(Math.min(stopAt-Number(p.executionUnits()),8192));
      if(stop.code===6){
        requests.push({at:Number(p.executionUnits()),pc:stop.pc,size:p.pendingModule().length});
        assert.equal(await p.compilePending(),true);
      }else if(stop.code!==0)break;
    }
    return {requests,stop};
  }
  const cold=await owner();
  const {requests,stop}=await drive(cold);
  assert.equal(stop.exit,37);
  assert.ok(requests.length>0);
  assert.ok(requests[0].size>0);
  assert.ok(cold.work().evictions>0n);
  assert.equal(cold.register(9),result);
  cold.releaseLearning();

  // A later process binds a retained region where it first gets there, and
  // can earn another start on the way. From then on nothing is new.
  let restored;
  for(let i=0;i<2;i++){
    const learned=await owner();
    restored=(await drive(learned)).requests;
    assert.equal(restored[0].size,0);
    learned.releaseLearning();
  }
  assert.ok(restored.length>=requests.length);
  assert.ok(restored.every(r=>r.size===0));
  for(const request of restored)for(let grant=0;grant<=6;grant++){
    const candidate=await owner(), reference=instantiate(mod,silent);
    reference.start(options);
    const until=request.at+grant;
    await drive(candidate,until);
    await drive(reference,until);
    assert.equal(candidate.executionUnits(),BigInt(until));
    assert.deepEqual(candidate.context(),reference.context());
    assert.equal(candidate.work().retired,reference.work().retired);
    assert.equal(candidate.run(0).code,0);
    for(const k of ['regionBuilds','emittedInstructions','learningRejected']){
      assert.equal(candidate.work()[k],0n,k);
    }
    assert.equal(candidate.resources().compilations,0);
    assert.equal((await drive(candidate)).stop.exit,37);
    assert.equal(candidate.register(9),result);
    candidate.releaseLearning();
  }
});

test('a cancelled producer cannot publish into its own retired slots',async t=>{
  const f=await assemble('mov $20000,%ebx\nlap: call target\ndec %ebx\njnz lap\n'+exit+
    'target: mov $32,%r10; add $5,%r10; mov %r10,cell(%rip); ret\n.data\ncell: .quad 0');
  assert.equal(f.native.status,37);
  const image=translate(f.bytes), cache=imageState(image).learning, mod=await image.module();
  const create=()=>{
    const p=instantiate(mod,()=>assert.fail('unexpected output'),{},cache);
    p.start(options);
    p.linkedEntries();
    return p;
  };
  const a=create(), b=create();
  for(const p of [a,b])assert.equal(p.run(100000).code,6);
  assert.equal(a.context().pc,b.context().pc);
  assert.deepEqual(a.pendingModule(),b.pendingModule());
  const real=WebAssembly.compile, gate=Promise.withResolvers();
  const jobs=t.mock.method(WebAssembly,'compile',async bytes=>{
    const compiled=await real.call(WebAssembly,bytes);
    await gate.promise;
    return compiled;
  });
  const aa=a.compilePending(), bb=b.compilePending();
  a.discard();
  gate.resolve();
  assert.deepEqual(await Promise.all([aa,bb]),[false,true]);
  assert.equal(jobs.mock.callCount(),1);
  assert.equal(a.resources().loopSlots,0);
  assert.equal(b.run(200000).exit,37);
  assert.equal(b.register(10),37n);
  b.releaseLearning();
});

test('a connected raw process counts its laps exactly and can import an SDK plan',async()=>{
  const silent=()=>assert.fail('unexpected output'), laps=20000;
  for(const nop of [false,true]){
    const f=await assemble('mov $'+laps+',%ebx; lap: lea leaf(%rip),%r11; call *%r11; dec %ebx; jnz lap; '+exit+
      'after_exit: nop\nleaf: '+(nop?'nop; ':'')+'mov %ebx,cell(%rip); ret\n.data\ncell: .quad 0');
    assert.equal(f.native.status,37);
    for(const sdkFirst of [false,true]){
      const image=translate(f.bytes), mod=await image.module();
      if(sdkFirst)assert.equal(await run(image,silent,options),37);
      const compiled=image.work.compiled;
      for(let i=0;i<2;i++){
        const root=new WebAssembly.Instance(mod,{io:{write:silent}}).exports;
        const resume=image.connect(root);
        const p=root.strings(6)>>>0;
        new Uint8Array(root.memory.buffer,p,6).set(new TextEncoder().encode('guest\0'));
        new DataView(root.memory.buffer).setUint32(root.lengths.value>>>0,5,true);
        let status=root.run(1,0,6,0n,0n);
        assert.equal(status,-2);
        while(status===-2)status=await resume();
        assert.equal(status,37);
        assert.equal(root.sods_pc(),f.symbols.get('after_exit'));
        assert.equal(root.sods_work(0),BigInt(4+laps*(6+Number(nop))));
        assert.equal(root.sods_work(10),root.sods_work(0));
        assert.ok(root.sods_work(9)>0n);
        assert.equal(root.sods_work(26),0n);
        if(sdkFirst&&i===0)assert.ok(compiled>0);
      }
    }
  }
});
