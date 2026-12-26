import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {assemble} from './support.ts';
import {open} from '../../src/sdk/index.ts';
import {imageState} from '../../src/sdk/image.ts';
import {attach,residentExports,type Engine} from '../../src/sdk/engine.ts';
import {learningCache} from '../../src/sdk/learning.ts';
import {meterLoader,parseMeterIdentity,payloadCalls} from './loader-meter.ts';

const compilerPath=process.env.SODS_WASM,meterPath=process.env.SODS_LOADER_METER;
assert(compilerPath && meterPath,'expected the actual compiler and loader meter identity');
const compiler=await readFile(compilerPath);
const identity=parseMeterIdentity(await readFile(meterPath,'utf8'));
const options={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
const loadSizes=(bytes: Uint8Array)=>{
  const view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength),at=Number(view.getBigUint64(32,true)),n=view.getUint16(56,true),loads=[];
  for(let i=0;i<n;i++){const p=at+i*56;if(view.getUint32(p,true)===1&&view.getBigUint64(p+32,true)>0n)loads.push({at:view.getBigUint64(p+16,true),size:Number(view.getBigUint64(p+32,true))});}
  return loads.sort((a,b)=>a.at<b.at?-1:1).map(s=>s.size);
};

test('actual payload initializer is called once per nonempty PT_LOAD, not per page',async t=>{
  const f=await assemble('mov $60,%eax; mov $37,%edi; syscall\n.data\n.fill 9001,1,0x59\n.bss\n.zero 8201');
  assert.equal(f.native.status,37);
  const instrumented=meterLoader(compiler,identity),nativeInstance=WebAssembly.Instance;let observed: WebAssembly.Exports|undefined;
  t.mock.method(WebAssembly,'Instance',function(m: WebAssembly.Module,i?: WebAssembly.Imports){const result=new nativeInstance(m,i);if(result.exports.__test_payload_calls)observed=result.exports;return result;});
  const translate=await open(instrumented);
  assert(observed,'expected the instrumented owner');
  assert.deepEqual(payloadCalls(observed),{calls:0,bytes:0,widths:[]});
  const image=translate(f.bytes),sizes=loadSizes(f.bytes);
  assert.ok(sizes.some(n=>n>8192),'positive multi-page payload');
  assert.deepEqual(payloadCalls(observed),{calls:sizes.length,bytes:sizes.reduce((a,b)=>a+b,0),widths:sizes});
  assert.equal(image.admission.frameCopiedBytes,sizes.reduce((a,b)=>a+b,0));
  const unmeasured=(await open(compiler))(f.bytes);
  assert.deepEqual(image.bytes,unmeasured.bytes,'measurement does not enter the root template');
  assert.deepEqual(image.admission,unmeasured.admission);
  translate(f.bytes);
  assert.equal(payloadCalls(observed).calls,2*sizes.length,'a second real admission is a positive count control');
});

test('generated Wasm is borrowed only for the synchronous native snapshot, then staging may grow and be reused',async t=>{
  const f=await assemble(`mov $5000,%ebx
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
end: ret`);
  assert.equal(f.native.status,37);
  const image=(await open(compiler))(f.bytes),state=imageState(image),module=await image.module();
  assert(state?.learning,'expected the Image learning cache');
  const cache=state.learning;
  let completePrefix: ReturnType<Engine['context']>|undefined;
  for(const learning of [undefined,cache]){
    const e=residentExports(module,()=>assert.fail('unexpected output'));
    const engine=attach(e,{},learning);engine.start(options);engine.compileEntries();
    assert.equal(engine.run(3).code,0);assert.equal(engine.run(45000).code,6);
    const pointer=e.sods_loop_pointer()>>>0,length=e.sods_loop_length()>>>0;
    const owned=engine.pendingModule(),stable=owned.slice();owned.fill(0);
    assert.deepEqual(engine.pendingModule(),stable,'public snapshot remains owned');
    // The linker keeps the parts of a body it needs; the whole is not copied.
    let copied=0,calls=0,detached=false;
    const slice=Uint8Array.prototype.slice,compile=WebAssembly.compile;
    const copyHook=t.mock.method(Uint8Array.prototype,'slice',function(this: Uint8Array,start?: number,end?: number){if(this.buffer===e.memory.buffer&&this.byteOffset===pointer&&this.byteLength===length&&start===undefined)copied++;return Reflect.apply(slice,this,[start,end]);});
    const submit = <T>(bytes: BufferSource, native: () => T) => {
      assert(bytes instanceof Uint8Array);
      assert.equal(bytes.buffer,e.memory.buffer);assert.equal(bytes.byteOffset,pointer);assert.equal(bytes.byteLength,length);
      assert.deepEqual(Buffer.from(bytes),Buffer.from(stable));calls++;
      const result=native();
      // Detach after the native snapshot, before either reply can bind.
      e.memory.grow(1);detached=bytes.byteLength===0;
      const p=e.sods_input(4096)>>>0;assert.ok(p);new Uint8Array(e.memory.buffer,p,4096).fill(0xa5);
      return result;
    };
    const Module = WebAssembly.Module;
    const compileHook=t.mock.method(WebAssembly,'compile',function(bytes: BufferSource){
      assert.ok(learning, 'the shared request uses native async compilation');
      return submit(bytes, () => Reflect.apply(compile,WebAssembly,[bytes]));
    });
    WebAssembly.Module = new Proxy(Module, {
      construct(target, args) {
        // The optional directory is constructed from its own custom section.
        if (args[0] instanceof ArrayBuffer) return Reflect.construct(target, args);
        assert.equal(learning, undefined, 'the private region uses the constructor');
        return submit(args[0], () => Reflect.construct(target,args));
      },
    });
    try {
      assert.equal(await engine.compilePending(),true);
    } finally {
      WebAssembly.Module = Module;
      copyHook.mock.restore();compileHook.mock.restore();
    }
    assert.equal(copied,0);assert.equal(calls,1);assert.equal(detached,true);
    const before=engine.work();
    assert.equal(engine.run(4).code,0);assert.equal(engine.register(7),37n);
    assert.equal(engine.context().pc,f.symbols.get('end'));assert.equal(engine.work().compiledRetired-before.compiledRetired,4n);
    assert.equal(engine.work().retired-before.retired,4n);assert.equal(engine.context().rflags&0x8d5n,0n);
    if(completePrefix)assert.deepEqual(engine.context(),completePrefix);else completePrefix=engine.context();
    assert.equal(engine.run(100000).exit,37);assert.equal(await engine.compilePending(),false);
  }
  const e=residentExports(module,()=>assert.fail('unexpected output'));
  const warm=attach(e,{},cache);warm.start(options);warm.compileEntries();
  assert.equal(warm.run(3).code,0);assert.equal(warm.run(1).code,6);
  const compile=t.mock.method(WebAssembly,'compile',()=>assert.fail('warm must reuse actual module'));
  assert.equal(await warm.compilePending(),true);assert.equal(warm.run(4).code,0);assert.equal(warm.work().compiledRetired,4n);
  // The first lap ends where every other does, but for the lap counter.
  assert(completePrefix);const context=warm.context(),laps=context.gpr[3];assert.equal(laps,5000n);
  assert.deepEqual({...context,gpr:context.gpr.with(3,completePrefix.gpr[3])},completePrefix);assert.equal(warm.work().retired,7n);
  for(const k of ['decoded','emittedInstructions','regionBuilds'] as const)assert.equal(warm.work()[k],0n,k);
  assert.equal(warm.run(100000).exit,37);compile.mock.restore();
  assert.equal(warm.resources().compilations,0);
  assert.equal(warm.work().regionBindings,1n);
});

test('an asynchronous compilation refusal releases the original byte charge after detachment',async()=>{
  const cache=learningCache(),receipt=Uint8Array.of(...new TextEncoder().encode('SDLEARN1'),1);
  const bytes=Uint8Array.of(0,97,115,109,1,0,0,0),failure=new Error('ordinary host compilation refusal');
  await assert.rejects(cache.compile(receipt,bytes,async source=>{
    const native=WebAssembly.compile(source);
    structuredClone(source.buffer,{transfer:[source.buffer]});
    await native;throw failure;
  }),error=>error===failure);
  assert.equal(bytes.byteLength,0);assert.equal(cache.stats().plans,0);assert.equal(cache.stats().bytes,0);
});
