import {directRecipes, directoryFactory, localModules} from "../../src/sdk/learning.ts";
import type {Engine} from '../../src/sdk/engine.ts';
import {imageLearning, learningStats} from './image-observations.ts';
import {mockInstance} from './startup-observation.ts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readCompiler,assemble,instantiate,module} from './support.ts';
import {open,run} from '../../src/sdk/index.ts';
import {openUserspace,startUserspace} from '../../src/sdk/userspace.ts';

const compiler=await readCompiler();
const options={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
// The handler returns often enough to earn a region. A later process has the
// recipe and binds it when it first gets there.
const body=`mov $5000,%ebx
lap: lea handler(%rip),%r11
call *%r11
dec %ebx
jnz lap
mov $60,%eax
syscall
handler: mov $255,%edi
add $1,%dil
inc %dil
adc $35,%dil
end: ret`;
const state=(e: Engine)=>({...e.context(),retired:e.work().retired});

test('same Image reuses real generated code with new dependency bindings and exact finite prefixes',async t=>{
  const f=await assemble(body);assert.equal(f.native.status,37);
  const image=(await open(compiler))(f.bytes),cache=imageLearning(image);
  const compilation=t.mock.method(WebAssembly,'compile',WebAssembly.compile);
  const cold=instantiate(await image.module(),()=>assert.fail('I/O'),{},cache);
  cold.start(options);cold.compileEntries();
  const earned=cold.run(45000);assert.equal(earned.code,6);assert.equal(earned.pc,f.symbols.get('handler'));
  const emitted=cold.pendingModule();assert.ok(WebAssembly.validate(emitted));
  assert.equal(await cold.compilePending(),true);assert.equal(cold.run(45000).exit,37);
  assert.ok(cold.work().compiledRetired>4n);
  const calls=compilation.mock.callCount();
  assert.equal(learningStats(cache).plans,1);assert.ok(learningStats(cache).rules>4);
  for(const budget of [0,1,2,3,4]){
    const fresh=instantiate(await image.module(),()=>assert.fail('I/O'),{},cache);
    fresh.start(options);fresh.compileEntries();
    const reference=instantiate(module,()=>assert.fail('I/O'));reference.load(f.bytes);
    reference.run(3);
    assert.equal(fresh.run(3).code,0);
    const atEntry=state(fresh);assert.deepEqual(atEntry,state(reference));
    assert.equal(fresh.run(1).code,6);assert.deepEqual(state(fresh),atEntry);
    assert.equal(fresh.pendingModule().length,0,'no new Wasm bytes emitted for an admitted recipe');
    assert.equal(await fresh.compilePending(),true);
    assert.equal(fresh.run(budget).code,0);assert.equal(reference.run(budget).code,0);
    assert.deepEqual(state(fresh),state(reference));
    assert.equal(fresh.work().compiledRetired,BigInt(budget));
    assert.equal(fresh.register(7),[0n,255n,0n,1n,37n][budget]);
    for(const key of ['decoded','emittedInstructions','regionBuilds'] as const)assert.equal(fresh.work()[key],0n,key);
    assert.equal(fresh.resources().compilations,0);assert.equal(fresh.work().regionBindings,1n);
    assert.equal(fresh.work().learningRejected,0n);assert.equal(fresh.run(45000).exit,37);
  }
  assert.equal(compilation.mock.callCount(),calls,'warm owners perform zero real WebAssembly.compile calls');
  assert.equal(learningStats(cache).importRefusals,0);
});

test('owned fresh and concurrent owners share preparation but not RAM, registers or module bindings',async t=>{
  const f=await assemble(`mov $20000,%ebx
lap: mov handler_cell(%rip),%r11
call *%r11
dec %ebx
jnz lap
mov $60,%eax
mov $37,%edi
syscall
handler: mov $1,%eax
mov $1,%edi
lea data(%rip),%rsi
mov $8,%edx
syscall
incq data(%rip)
ret
.data
data: .quad 17
handler_cell: .quad handler`);
  assert.equal(f.native.status,37);
  const image=(await open(compiler))(f.bytes);
  const bindings: {module: WebAssembly.Module; memory: WebAssembly.Memory}[]=[];
  mockInstance(t,(module,imports,instantiate)=>{
    if(imports?.engine){
      const memory=imports.engine.memory;
      assert(memory instanceof WebAssembly.Memory);
      bindings.push({module,memory});
    }
    return instantiate();
  });
  const compile=t.mock.method(WebAssembly,'compile',WebAssembly.compile);
  const launch=async()=>{const chunks: Buffer[]=[];assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);chunks.push(Buffer.from(b));return b.length;},options),37);assert.deepEqual(Buffer.concat(chunks),f.native.stdout);};
  // The second process reaches the retained regions earlier, so one more
  // start can earn its own. After that no process compiles anything.
  await launch();await launch();const once={...image.work},calls=compile.mock.callCount();
  await Promise.all([launch(),launch()]);await launch();
  assert.ok(once.compiled>0);
  for(const key of ['decoded','compiled'] as const)assert.equal(image.work[key],once[key],key);
  assert.equal(compile.mock.callCount(),calls);
  assert.equal(bindings.length,image.work.links);assert.equal(new Set(bindings.map(b=>b.module)).size,once.compiled);
  assert.equal(new Set(bindings.map(b=>b.memory)).size,5);
  assert.equal(learningStats(imageLearning(image)).importRefusals,0);
});

test('new Image and explicit PIE placements do not share a compiled preparation cache',async()=>{
  const f=await assemble(body,true);const translate=await open(compiler);
  const images=[translate(f.bytes,{loadBias:0x20000000n}),translate(f.bytes,{loadBias:0x100000000n})];
  for(const image of images){assert.equal(await run(image,()=>assert.fail('I/O'),options),37);assert.equal(image.work.compiled,1);}
  assert.notEqual(imageLearning(images[0]),imageLearning(images[1]));
});

test('external owners reuse the same learned unit while syscall results remain owner-local',async()=>{
  const f=await assemble(`mov $5000,%r12d
lap: lea handler(%rip),%r11
call *%r11
dec %r12d
jnz lap
mov $60,%eax
syscall
handler: mov $39,%eax
mov $0,%ebx
inc %ebx
xor %ebx,%ebx
syscall
mov %eax,%edi
ret`);
  const image=(await openUserspace(compiler))(f.bytes);
  async function launch(result: bigint){
    let stop=await startUserspace(image,options),calls=0;
    for(;;){
      if(stop.kind==='need-code'){stop=await stop.resume();continue;}
      assert.equal(stop.kind,'syscall');
      if(stop.number===60n)break;
      assert.equal(stop.number,39n);calls++;stop=stop.resume(result);
    }
    assert.equal(calls,5000);assert.equal(stop.args[0],result);
    assert.equal(stop.exit(Number(result)).status,Number(result));
  }
  await launch(37n);const cold=image.work.compiled;assert.ok(cold>0);
  await launch(19n);const first={...image.work};await Promise.all([launch(53n),launch(71n)]);
  assert.equal(image.work.compiled,first.compiled);
  // A return address can be reached before its catalog section arrives, so
  // a process may decode that one instruction itself.
  assert.ok(image.work.decoded-first.decoded<=2);
  assert.ok(image.work.links-first.links>=2*cold);
});

test('placement-capacity eviction does not regenerate code for the second visit',async t=>{
  const f=await assemble(`mov $2,%r12d
again: mov $20000,%ebx
lap: lea handler(%rip),%r11
call *%r11
dec %ebx
jnz lap
.rept 65536
nop
.endr
dec %r12d
jnz again
mov $60,%eax
mov $37,%edi
syscall
handler: mov $1,%eax
mov $1,%edi
lea data(%rip),%rsi
mov $8,%edx
syscall
ret
.data
data:.quad 0x1234567890abcdef`);
  assert.equal(f.native.status,37);assert.equal(f.native.stdout.length,320000);
  const image=(await open(compiler))(f.bytes),cache=imageLearning(image);
  const compile=t.mock.method(WebAssembly,'compile',WebAssembly.compile);
  let first: ReturnType<Engine['work']> | undefined,calls: number | undefined;
  for(let owner=0;owner<2;owner++){
    const chunks: Buffer[]=[],engine=instantiate(await image.module(),(fd,b)=>{assert.equal(fd,1);chunks.push(Buffer.from(b));return b.length;},{},cache);
    engine.start(options);engine.compileEntries();let stop,requests=0;
    for(let turn=0;turn<4000;turn++){
      stop=engine.run(257);
      if(stop.code===6){requests++;assert.equal(await engine.compilePending(),true);continue;}
      if(stop.code!==0)break;
    }
    assert.equal(stop?.exit,37);assert.deepEqual(Buffer.concat(chunks),f.native.stdout);
    const work=engine.work();assert.ok(work.evictions>0n);assert.equal(work.invalidated,0n);
    assert.ok(requests>=1);assert.equal(work.regionBindings,BigInt(requests));
    // One visit retires fewer than 240,000 instructions, so both ran compiled.
    assert.ok(work.compiledRetired>240000n);
    assert.equal(work.learningRejected,0n);
    if(owner===0){assert.equal(work.regionBuilds,1n);first=work;calls=compile.mock.callCount();}
    else {assert(first);assert.equal(work.retired,first.retired);assert.ok(work.decoded<=1n);for(const k of ['regionBuilds','emittedInstructions'] as const)assert.equal(work[k],0n,k);assert.equal(engine.resources().compilations,0);assert.equal(compile.mock.callCount(),calls);}
  }
});

test('a live compiled data-guard decline executes one precise resident operation instead of rebinding',async()=>{
  const f=await assemble(`lea data(%rip),%r12
mov $5000,%ebx
lap: lea handler(%rip),%r11
call *%r11
dec %ebx
jnz lap
xor %r12d,%r12d
lea handler(%rip),%r11
call *%r11
mov $60,%eax
mov $37,%edi
syscall
handler: mov (%r12),%rax
inc %rax
inc %rax
inc %rax
ret
.data
data:.quad 17`,false,false);
  const image=(await open(compiler))(f.bytes),cache=imageLearning(image);
  for(let owner=0;owner<2;owner++){
    const engine=instantiate(await image.module(),()=>assert.fail('I/O'),{},cache);
    engine.start(options);engine.compileEntries();let stop,requests=0;
    for(let turn=0;turn<8;turn++){
      stop=engine.run(65536);
      if(stop.code===6){requests++;assert.equal(await engine.compilePending(),true);continue;}
      break;
    }
    assert.equal(requests,1);assert.equal(stop?.code,2);assert.equal(stop.pc,f.symbols.get('handler'));assert.equal(stop.fault,0n);
    assert.ok(engine.work().compiledRetired>4n);assert.equal(engine.work().regionBindings,1n);
    const reference=instantiate(module,()=>assert.fail('I/O'));reference.load(f.bytes,options);
    let checked=reference.run(65536);
    while(checked.code===0||checked.code===6)checked=reference.run(65536);
    assert.equal(checked.code,2);assert.deepEqual(state(engine),state(reference));
  }
});

import './register-loop/owner.ts';

test('a slow host turn cannot fragment a short learned indirect loop', async t => {
  const f = await assemble(`lea first(%rip),%r10
mov %r10,ptr(%rip)
mov $20000,%r12d
xor %r13d,%r13d
jump: inc %r13d
jmp *ptr(%rip)
ud2
first: lea second(%rip),%r10
mov %r10,ptr(%rip)
jmp jump
second: dec %r12d
jne jump
cmp $20001,%r13d
jne bad
mov $37,%edi
mov $60,%eax
syscall
bad: ud2
.data
ptr: .quad 0`);
  assert.equal(f.native.status, 37);
  const image = (await open(compiler))(f.bytes);
  let now = 0, tick = 0;
  t.mock.method(performance, 'now', () => now += tick);
  const launch = () => run(image, () => assert.fail('unexpected write'));
  assert.equal(await launch(), 37);
  const first = {...image.work};
  assert.ok(first.compiled > 0);
  for (tick of [10, 1, 3, 0]) {
    assert.equal(await launch(), 37);
    for (const field of ['decoded','emitted','units','compiled'] as const)
      assert.equal(image.work[field], first[field], field);
  }
});

test('private code reuses exact bytes and still binds each current request separately', async t => {
  // Use the real directory and JS compiler. Only the requesting CPU is scripted.
  const memory = new WebAssembly.Memory({initial: 1});
  const table = new WebAssembly.Table({element: 'anyfunc', initial: 1});
  const code = Uint8Array.of(0,97,115,109,1,0,0,0, 1,5,1,96,0,1,127, 3,2,1,0,
    7,7,1,3,114,117,110,0,0, 10,6,1,4,0,65,1,11);
  let owner = 1n, request = 1n;
  const replies: number[] = [];
  const e = {
    memory, __indirect_function_table: table, sods_clock() {},
    sods_owner: () => owner, sods_loop_request: () => request, sods_loop_artifact: () => 0,
    sods_loop_pointer: () => 8, sods_loop_length: () => code.length, sods_released_slot: () => -1,
    sods_bind(id: bigint, slot: number) {
      assert.equal(id, request);
      replies.push(table.get(slot)());
      return 1;
    },
    sods_discard() { owner++; }
  };
  mockInstance(t, (m, _imports, create) => m === module ? {exports: e} : create());
  const engine = instantiate(module, () => assert.fail('no output'));
  const write = () => new Uint8Array(memory.buffer, 8, code.length).set(code);
  write();
  const first = engine.compilePending();
  memory.grow(1);
  new Uint8Array(memory.buffer, 8, code.length).fill(0);
  assert.deepEqual(replies, []);
  assert.equal(await first, true);
  write();
  request++;
  const stale = engine.compilePending();
  request++;
  assert.equal(await stale, false);
  assert.equal(await engine.compilePending(), true);
  assert.equal(engine.resources().compilations, 1);
  assert.equal(engine.resources().loopSlots, 2);
  code[code.length - 2] = 2; // same length, different output
  write();
  request++;
  assert.equal(await engine.compilePending(), true);
  assert.equal(engine.resources().compilations, 2);
  const pending = engine.compilePending();
  engine.discard();
  assert.equal(await pending, false);
  assert.deepEqual(replies, [1, 1, 2]);
  assert.equal(engine.resources().loopSlots, 0);
});

test('a private directory evicts in insertion order and retries failed compilation', async () => {
  const cache = localModules(module);
  const bytes = (n: number) => Uint8Array.of(0,97,115,109,1,0,0,0, 0,3,0,n & 255,n >> 8);
  let calls = 0;
  const compile = async (source: Uint8Array<ArrayBuffer>) => {
    calls++;
    return new WebAssembly.Module(source);
  };
  const first = await cache(bytes(0), compile);
  for (let n = 1; n < 512; n++) await cache(bytes(n), compile);
  assert.equal(await cache(bytes(0), compile), first);
  await cache(bytes(512), compile);
  assert.equal(calls, 513);
  assert.notEqual(await cache(bytes(0), compile), first);
  assert.equal(calls, 514);
  await assert.rejects(cache(bytes(513), async () => { throw new Error('producer failed'); }), /producer failed/);
  assert.ok(await cache(bytes(513), compile));
  assert.equal(calls, 515);
});

test('one Direct runner shares only exact code and preserves private artifacts across eviction', async () => {
  const directory = directoryFactory(module);
  const launch = directRecipes(directory);
  const a = launch(), b = launch();
  const receipt = Uint8Array.of(...new TextEncoder().encode('S20JQ002'), 1);
  const bytes = (n: number) => Uint8Array.of(0,97,115,109,1,0,0,0, 0,3,0,n & 255,n >> 8);
  let calls = 0;
  const compile = async (source: Uint8Array<ArrayBuffer>) => {
    calls++;
    return new WebAssembly.Module(source);
  };
  const [first, second] = await Promise.all([
    a.compile(receipt, bytes(0), compile), b.compile(receipt, bytes(0), compile),
  ]);
  assert.equal(calls, 1);
  assert.ok(first.id && second.id);
  assert.equal(a.module(first.id), b.module(second.id));
  // An identical receipt with different emitted bytes is a different job.
  const changed = await launch().compile(receipt, bytes(1), compile);
  assert.notEqual(changed.module, first.module);
  const other = directRecipes(directory);
  assert.notEqual((await other().compile(receipt, bytes(0), compile)).module, first.module);
  assert.equal(calls, 3);
  for (let i = 2; i <= 512; i++) await launch().compile(receipt, bytes(i), compile);
  assert.notEqual((await launch().compile(receipt, bytes(0), compile)).module, first.module);
  assert.equal(a.module(first.id), first.module);
  assert.equal(b.module(second.id), second.module);

  const bad = async () => { throw new Error('compilation failed'); };
  const retry = launch();
  await Promise.all([retry, launch()].map(owner =>
    assert.rejects(owner.compile(receipt, bytes(513), bad), /compilation failed/)));
  assert.ok((await retry.compile(receipt, bytes(513), compile)).id);
});
