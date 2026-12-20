import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {assemble, instantiate} from './support.mjs';
import {imageState} from '../../src/image.mjs';
import {open, run} from '../../src/index.mjs';

const translate = await open(await readFile(process.env.SODS_WASM));
const options = {argv:['guest'], env:[], randomBytes:new Uint8Array(16)};
const linked = 'lea launch(%rip),%r11; jmp *%r11\nlaunch:nop\n';
const exit = 'mov $60,%eax; mov $37,%edi; syscall\n';
function calls(n, body) {
  const numbers = Array.from({length:n}, (_,i)=>i);
  return [numbers.map(i=>'call site'+i).join('\n')+'\n',
    numbers.map(i=>'site'+i+': '+body(i)+'; ret').join('\n')+'\n'];
}

test('more than 1,024 distinct cold entry PCs share an exact typed module, not data or authority', async t=>{
  const n = 1056;
  const [invoke, bodies] = calls(n, i=>{
    const r = '%r'+(8+i%3);
    const x = 71*i+31;
    return 'mov $'+x+','+r+'; cmp $'+x+','+r+'; jne bad; mov '+r+',data+'+(8*i)+'(%rip)';
  });
  const f = await assemble(linked+invoke+
    'mov $1,%eax; mov $1,%edi; lea data(%rip),%rsi; mov $'+(8*n)+',%edx; syscall\n'+
    exit+bodies+'bad: ud2\n.data\ndata: .space '+(8*n));
  assert.equal(f.native.status,37);
  assert.equal(f.native.stdout.length,n*8);
  const image = translate(f.bytes);
  await image.module();
  const Real = WebAssembly.Instance, bindings = [], roots = [];
  t.mock.method(WebAssembly, 'Instance', function(m, imports) {
    const result = new Real(m, imports);
    if (imports?.engine) bindings.push({module:m,memory:imports.engine.memory});
    if (imports?.io && result.exports.sods_run) roots.push(result.exports);
    return result;
  });
  const jobs = t.mock.method(WebAssembly,'compile',WebAssembly.compile);
  async function launch() {
    const chunks=[];
    assert.equal(await run(image,(fd,b)=>{
      assert.equal(fd,1);
      chunks.push(Buffer.from(b));
      return b.length;
    },options),37);
    assert.deepEqual(Buffer.concat(chunks),f.native.stdout);
  }
  await launch();
  const first = bindings.splice(0), modules = new Set(first.map(b=>b.module));
  const callsBefore = jobs.mock.callCount(), stats = imageState(image).learning.stats();
  assert.ok(first.length>=n);
  assert.ok(modules.size<n/4);
  assert.ok(stats.plans<=1024);
  assert.equal(stats.rejectedPlans,0);
  assert.equal(stats.importRefusals,0);
  await Promise.all([launch(),launch()]);
  assert.equal(jobs.mock.callCount(),callsBefore);
  assert.equal(new Set(roots.map(e=>e.memory)).size,3);
  for(const e of roots.slice(1)){
    for(const i of [0,10]) assert.equal(e.sods_work(i),roots[0].sods_work(i));
    for(const i of [2,20,24,26]) assert.equal(e.sods_work(i),0n);
    const bound = bindings.filter(b=>b.memory===e.memory);
    assert.ok(bound.length>=n);
    assert.ok(bound.every(b=>modules.has(b.module)));
  }
});

test('budget cuts within a learned prefix keep flags, memory reads and entry rights after eviction',async()=>{
  const [invoke, bodies] = calls(68,i=>'mov $'+i+',%eax');
  const f = await assemble(linked+invoke+
    'call prefix\n.rept 65536\nnop\n.endr\ncall prefix\n'+exit+bodies+
    'prefix: mov data(%rip),%r9; add $1,%r9; cmp $43,%r9; mov %r9,data(%rip); ret\n.data\ndata: .quad 41');
  assert.equal(f.native.status,37);
  const image = translate(f.bytes), mod = await image.module(), cache=imageState(image).learning;
  const silent = ()=>assert.fail('unexpected output');
  const prefix = f.symbols.get('prefix');
  async function owner() {
    const p = instantiate(mod,silent,{},cache);
    p.start(options);
    p.linkedEntries();
    return p;
  }
  async function drive(p,stopAt=100000){
    const requests=[];
    let stop;
    for (let i=0;i<300;i++){
      const left=stopAt-Number(p.executionUnits());
      if(left<=0)break;
      stop=p.run(Math.min(left,1024));
      if(stop.code===6){
        if(stop.pc===prefix)requests.push({at:Number(p.executionUnits()),size:p.pendingModule().length});
        assert.equal(await p.compilePending(),true);
      }else if(stop.code!==0)break;
    }
    return {requests,stop};
  }
  const cold=await owner();
  const {requests,stop}=await drive(cold);
  assert.equal(stop.exit,37);
  assert.equal(requests.length,2);
  assert.ok(requests[0].size>0);
  assert.equal(requests[1].size,0);
  assert.ok(cold.work().evictions>0n);
  assert.equal(cold.register(9),43n);
  cold.releaseLearning();

  for(const request of requests)for(let grant=0;grant<=3;grant++){
    const candidate=await owner(), reference=instantiate(mod,silent);
    reference.start(options);
    const until=request.at+grant;
    await drive(candidate,until);
    await drive(reference,until);
    assert.equal(candidate.executionUnits(),BigInt(until));
    assert.deepEqual(candidate.context(),reference.context());
    assert.equal(candidate.work().retired,reference.work().retired);
    assert.equal(candidate.run(0).code,0);
    assert.equal((await drive(candidate)).stop.exit,37);
    assert.equal(candidate.register(9),43n);
    for(const k of ['regionBuilds','emittedInstructions','decoded','learningRejected']){
      assert.equal(candidate.work()[k],0n,k);
    }
    assert.equal(candidate.resources().compilations,0);
    candidate.releaseLearning();
  }
});

test('a cancelled template producer cannot publish into its own retired slots',async t=>{
  const [invoke,bodies]=calls(68,i=>'mov $'+i+',%eax');
  const f=await assemble(linked+invoke+'call target\n'+exit+bodies+
    'target: mov $32,%r10; add $5,%r10; mov %r10,cell(%rip); ret\n.data\ncell: .quad 0');
  assert.equal(f.native.status,37);
  const image=translate(f.bytes), cache=imageState(image).learning, mod=await image.module();
  const create=()=>{
    const p=instantiate(mod,()=>assert.fail('unexpected output'),{},cache);
    p.start(options);
    p.linkedEntries();
    return p;
  };
  const a=create(), b=create(), target=f.symbols.get('target');
  for(let i=0;i<100;i++){
    for(const p of [a,b])assert.equal(p.run(8192).code,6);
    assert.equal(a.context().pc,b.context().pc);
    if(a.context().pc===target)break;
    assert.deepEqual(await Promise.all([a.compilePending(),b.compilePending()]),[true,true]);
  }
  assert.equal(a.context().pc,target);
  assert.deepEqual(a.pendingModule(),b.pendingModule());
  assert.ok(WebAssembly.Module.imports(new WebAssembly.Module(a.pendingModule())).some(i=>i.name==='stack'));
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
  assert.equal(b.run(8192).exit,37);
  assert.equal(b.register(10),37n);
  b.releaseLearning();
});

test('an unretained short entry has identical cold, reused-prefix and raw bytes',async t=>{
  // Distinct non-template PCs fill the receipt table. Their identical code
  // must not consume a second native reservation. The last PC needs a new
  // body but cannot retain it; compiling again still has to be deterministic.
  const blocks=Array.from({length:1024},(_,i)=>
    'b'+i+': inc %r8; lea b'+(i+1)+'(%rip),%r13; jmp *%r13').join('\n');
  const f=await assemble('lea first(%rip),%r13; call *%r13; ud2\n'+
    'first: xor %r8,%r8; lea b0(%rip),%r13; jmp *%r13\n'+blocks+'\nb1024: '+exit);
  assert.equal(f.native.status,37);
  const image=translate(f.bytes), mod=await image.module(), jobs=[];
  const compiler=WebAssembly.compile;
  t.mock.method(WebAssembly,'compile',function(bytes) {
    jobs.push(Buffer.from(bytes));
    return compiler.call(WebAssembly,bytes);
  });
  const silent=()=>assert.fail('unexpected output');
  const stats=()=>imageState(image).learning.stats();
  assert.equal(await run(image,silent,options),37);
  assert.equal(stats().plans,1024);
  assert.ok(stats().rejectedPlans>0);
  assert.equal(jobs.length,3);
  assert.equal(await run(image,silent,options),37);
  assert.equal(jobs.length,4);
  assert.deepEqual(jobs[3],jobs[2]);
  const root=new WebAssembly.Instance(mod,{io:{write:silent}}).exports;
  const resume=image.connect(root);
  const p=root.strings(6)>>>0;
  new Uint8Array(root.memory.buffer,p,6).set(new TextEncoder().encode('guest\0'));
  new DataView(root.memory.buffer).setUint32(root.lengths.value>>>0,5,true);
  let status=root.run(1,0,6,0n,0n);
  for(let i=-1;i<=1024;i++){
    assert.equal(status,-2);
    assert.equal(root.sods_pc(),f.symbols.get(i<0?'first':'b'+i));
    assert.equal(jobs.length,4);
    status=await resume();
  }
  assert.equal(status,37);
  assert.equal(jobs.length,5);
  assert.deepEqual(jobs[4],jobs[2]);
  assert.equal(stats().plans,1024);
});

test('a connected raw return keeps its resident boundary and can still import an SDK plan',async()=>{
  const silent=()=>assert.fail('unexpected output');
  for(const nop of [false,true]){
    const f=await assemble('lea leaf(%rip),%r11; call *%r11; '+exit+
      'after_exit: nop\nleaf: '+(nop?'nop; ':'')+'ret');
    assert.equal(f.native.status,37);
    for(const sdkFirst of [false,true]){
      const image=translate(f.bytes), mod=await image.module();
      if(sdkFirst)assert.equal(await run(image,silent,options),37);
      for(let i=0;i<2;i++){
        const root=new WebAssembly.Instance(mod,{io:{write:silent}}).exports;
        const resume=image.connect(root);
        const p=root.strings(6)>>>0;
        new Uint8Array(root.memory.buffer,p,6).set(new TextEncoder().encode('guest\0'));
        new DataView(root.memory.buffer).setUint32(root.lengths.value>>>0,5,true);
        let status=root.run(1,0,6,0n,0n);
        if(sdkFirst||nop){
          assert.equal(status,-2);
          assert.equal(root.sods_pc(),f.symbols.get('leaf'));
          assert.equal(root.sods_work(0),2n);
          assert.equal(root.sods_work(10),2n);
          status=await resume();
        }
        assert.equal(status,37);
        assert.equal(root.sods_pc(),f.symbols.get('after_exit'));
        assert.equal(root.sods_work(0),nop?7n:6n);
        assert.equal(root.sods_work(10),root.sods_work(0));
        assert.equal(root.sods_work(9),BigInt(nop)+BigInt(sdkFirst));
        assert.equal(root.sods_work(20),nop&&!sdkFirst&&!i?1n:0n);
        assert.equal(root.sods_work(26),0n);
      }
    }
  }
});
