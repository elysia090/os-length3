// Exercise the SDK and native WebAssembly boundary without a compiler build.
// The fake resident supplies ABI responses. It does not execute guest code.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync} from 'node:child_process';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {openDirect, open, openFixed} from '../../src/index.mjs';
import {attach} from '../../src/engine.mjs';

const empty = Uint8Array.of(0,97,115,109,1,0,0,0);
const runner = Uint8Array.of(...empty, 1,4,1,96,0,0, 3,2,1,0,
  7,7,1,3,114,117,110,0,0, 10,4,1,2,0,11);
const directory = new TextEncoder().encode('sods.directory');
const resident = new WebAssembly.Module(Uint8Array.of(...empty,0,
  1+directory.length+empty.length,directory.length,...directory,...empty));
const Native = WebAssembly.Instance;
const Module = WebAssembly.Module;
const options = {randomBytes:new Uint8Array(16)};

function fixture(t,{n=1, bytes=runner, field=0, stop=1, profile=0x20145102}={}) {
  const events=[];
  const ptr=64;
  const memory=new WebAssembly.Memory({initial:1});
  const table=new WebAssembly.Table({initial:1,element:'anyfunc'});
  if (bytes) {
    const view=new DataView(memory.buffer,ptr);
    view.setUint32(0,n,true);
    if(field) view.setUint32(field,1,true);
    new Uint8Array(memory.buffer,ptr+16).set(bytes);
  }
  const e={memory, __indirect_function_table:table,
    sods_prepare_direct_v1:()=>1, sods_source_begin:()=>1, sods_source_length:()=>0,
    sods_input:()=>4096, sods_start:()=>1, sods_clock(){},
    sods_entry_packet(k) {
      if(k===1) return bytes ? bytes.length+16 : 0;
      if(k===0) return ptr;
      events.push('release');
      new Uint8Array(memory.buffer,ptr,16+bytes.length).fill(0);
      memory.grow(1);
      return 0;
    },
    sods_entry_bind(base){events.push(['bind',base]); return 1;},
    sods_program_contract:()=>profile, sods_retain_preparation:()=>1,
    sods_private_recipe_retention(){events.push('retain');return 1;},
    sods_entry_enable:()=>1, sods_linked_entries:()=>1, sods_entry_work:()=>1,
    sods_work:()=>0n, sods_run_cooperative:()=>stop, sods_exit:()=>37,
    sods_released_slot:()=>-1, sods_pc(){events.push('pc');return 0x1234n;},
    sods_flags:()=>0n, sods_fault_address:()=>0n
  };
  t.mock.method(WebAssembly,'Instance',function(m,imports){
    if(m===resident) return {exports:e};
    if(imports?.entry) {
      assert.equal(imports.entry.memory,memory);
      assert.equal(imports.entry.table,table);
      events.push('peer');
    }
    return new Native(m,imports);
  });
  return {e,events,launch:async()=> (await openDirect(resident))(Uint8Array.of(1),()=>0,options)};
}

test('native Direct consumes a peer before release and binds after release',async t=>{
  const {launch,events}=fixture(t);
  const raw=Uint8Array.prototype.slice;
  let copies=0;
  t.mock.method(Uint8Array.prototype,'slice',function(...args){
    if(this.byteOffset===64 && this.length===runner.length+16) ++copies;
    return Reflect.apply(raw,this,args);
  });
  assert.equal(await launch(),37);
  assert.equal(copies,0);
  assert.deepEqual(events,['release','peer',['bind',1],'retain']);
});

test('an instrumented Module receives only an independent copy',async t=>{
  const {events}=fixture(t);
  const run=await openDirect(resident);
  let saved;
  t.mock.method(WebAssembly,'Module',function(bytes){
    if (bytes.length===runner.length) {
      assert.deepEqual(events,['release']);
      saved=bytes;
    }
    return new Module(bytes);
  });
  assert.equal(await run(Uint8Array.of(1),()=>0,options),37);
  assert.equal(saved.buffer.byteLength,runner.length);
  assert.deepEqual(saved,runner);
});

test('resident prefix requires no packet or peer',async t=>{
  const {launch,events}=fixture(t,{bytes:null});
  assert.equal(await launch(),37);
  assert.deepEqual(events,['retain']);
});
test('zero-function Direct packet still binds',async t=>{
  const {launch,events}=fixture(t,{n:0,bytes:new Uint8Array(0)});
  assert.equal(await launch(),37);
  assert.deepEqual(events,['release',['bind',1],'retain']);
});
for(const [label,args,pattern] of [
  ['bad peer',{bytes:Uint8Array.of(1)},WebAssembly.CompileError],
  ['missing peer',{bytes:new Uint8Array(0)},/invalid initial entry packet/],
  ['extra peer',{n:0},/invalid initial entry packet/],
  ...[4,8,12].map(field=>['nonempty header field '+field,{field},/invalid initial entry packet/])
]) test(label+' releases once and cannot bind',async t=>{
  const {launch,events}=fixture(t,args);
  await assert.rejects(launch(),pattern);
  assert.deepEqual(events,['release']);
});
test('owned stop retains trap PC and public run still exposes full state',async t=>{
  const {launch,e}=fixture(t,{bytes:null,stop:3});
  await assert.rejects(launch(),/stopped \(3\) at 0x1234/);
  e.sods_run=()=>1;
  assert.deepEqual(attach(e).run(3),{code:1,exit:37,pc:0x1234n,flags:0n,fault:0n});
});

for(const scoped of [false,true]) test('one scope lookup, independent bindings, scoped='+scoped,async t=>{
  const tag=new TextEncoder().encode('sods.scoped-read.v1');
  const mod=new Module(scoped? Uint8Array.of(...runner,0,tag.length+1,tag.length,...tag):runner);
  const custom=Module.customSections;
  let scans=0,instances=0,binds=0;
  t.mock.method(Module,'customSections',function(m,name){
    if(m===mod) scans++;
    return custom(m,name);
  });
  t.mock.method(WebAssembly,'Instance',function(m,imports){
    if(m===mod) {
      ++instances;
      assert.equal(imports.engine.read,scoped?fast:ordinary);
    }
    return new Native(m,imports);
  });
  function ordinary() {}
  function fast() {}
  for(let i=0;i<2;i++) {
    const table=new WebAssembly.Table({initial:1,element:'anyfunc'});
    const cpu=attach({
      memory:new WebAssembly.Memory({initial:1}),__indirect_function_table:table,
      sods_clock(){},sods_loop_request:()=>1n,sods_owner:()=>BigInt(i),
      sods_catalog_export:()=>0,sods_loop_artifact:()=>1,sods_region_read:ordinary,
      sods_released_slot:()=>-1,sods_region_scoped_read:fast,
      sods_bind(request,slot){assert.equal(typeof table.get(slot),'function');binds++;return 1;}
    },{}, {owner(){return {};},module(){return mod;}});
    for(let j=0;j<3;j++) assert.equal(await cpu.compilePending(),true);
    assert.equal(cpu.resources().loopSlots,3);
  }
  assert.deepEqual([scans,instances,binds],[1,6,6]);
});

test('a private owner can request its first lazy recipe after launch',async t=>{
  const {e,events,launch}=fixture(t,{bytes:null});
  let ready=false;
  Object.assign(e,{
    sods_run_cooperative:()=>ready?1:6, sods_owner:()=>1n,
    sods_loop_request:()=>1n, sods_loop_artifact:()=>0,
    sods_learning_export(){
      const receipt=new TextEncoder().encode('S20JQ002');
      new Uint8Array(e.memory.buffer,8192).set([...receipt,1]);
      return 9;
    },
    sods_input_pointer:()=>8192,
    sods_loop_pointer:()=>12288,
    sods_loop_length:()=>runner.length,
    sods_bind(request,slot){
      assert.equal(typeof e.__indirect_function_table.get(slot),'function');
      ready=true;
      events.push('compiled');
      return 1;
    }
  });
  new Uint8Array(e.memory.buffer,12288).set(runner);
  assert.equal(await launch(),37);
  assert.deepEqual(events,['retain','compiled']);
});

test('Direct build keeps the directory and executable and excludes the link template',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'sods-direct-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  const script=fileURLToPath(new URL('../../src/build/compiler.ts',import.meta.url));
  const input=join(dir,'resident'),index=join(dir,'index');
  await writeFile(input,runner);
  await writeFile(index,empty);
  const build=async mode=>{
    const out=join(dir,mode.length?'direct':'regular');
    execFileSync(process.execPath,[script,input,out,index,...mode]);
    return readFile(out);
  };
  const a=await build([]),b=await build(['--direct']);
  const full=new Module(a),direct=new Module(b);
  assert.deepEqual(Module.exports(full),Module.exports(direct));
  assert.deepEqual(Module.customSections(full,'sods.directory'),Module.customSections(direct,'sods.directory'));
  assert.equal(Module.customSections(full,'sods.engine').length,1);
  assert.equal(Module.customSections(direct,'sods.engine').length,0);
  assert.equal(b.length+runner.length+14,a.length);
  assert.equal(typeof await openDirect(direct),'function');
  await assert.rejects(open(direct),/sods.engine/);
  await assert.rejects(openFixed(direct),/sods.engine/);
});

// make check-startup supplies both real Rust outputs. Exercise two owners of
// each runner and compare to native Linux, including an observable carry chain.
if (process.env.SODS_DIRECT_WASM) test('real Direct distribution agrees with Linux and full compiler',async()=>{
  const {assemble}=await import('./support.mjs');
  const full=await readFile(process.env.SODS_WASM);
  const direct=await readFile(process.env.SODS_DIRECT_WASM);
  const a=new Module(full),b=new Module(direct);
  assert.deepEqual(Module.exports(a),Module.exports(b));
  assert.deepEqual(Module.imports(a),Module.imports(b));
  assert.deepEqual(Module.customSections(a,'sods.directory'),Module.customSections(b,'sods.directory'));
  assert.equal(Module.customSections(b,'sods.engine').length,0);
  const [template]=Module.customSections(a,'sods.engine');
  assert.ok(direct.subarray(0,template.byteLength).equals(Buffer.from(template)));
  const launchers=[await openDirect(full),await openDirect(direct),await openDirect(b)];
  const write='mov $1,%eax; mov $1,%edi; lea text(%rip),%rsi; mov $1,%edx; syscall';
  for(const seq of [
    'mov $37,%r12d',
    'jmp ready; ud2; ready: mov $37,%r12d',
    'mov $67,%eax; cmp $0,%al\n.rept 1500\nadc $1,%al\n.endr\nmov %eax,%r12d'
  ]){
    const {bytes,native}=await assemble([seq,write,
      'mov $60,%eax; mov %r12d,%edi; syscall','text: .ascii "x"'].join('\n'));
    assert.ifError(native.error);
    assert.equal(native.status,37);
    for(const run of launchers) for(let i=0;i<2;i++) {
      const parts=[];
      const status=await run(bytes,(fd,b)=>{
        assert.equal(fd,1);
        parts.push(Buffer.from(b));
        return b.length;
      },options);
      assert.equal(status,native.status);
      assert.deepEqual(Buffer.concat(parts),native.stdout);
    }
  }
});
