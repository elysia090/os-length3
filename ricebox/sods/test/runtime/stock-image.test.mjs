import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {createHash,randomBytes} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {open,run} from '../../src/index.mjs';
const pins={bash:'b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f',busybox:'5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63',grants:'49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23'};
const paths={bash:process.env.SODS_BASH_ELF,busybox:process.env.SODS_BUSYBOX_ELF,grants:process.env.SODS_INPUT_GRANTS};
const data={};
for(const [name,path]of Object.entries(paths)){
  if(!path)throw new Error(`missing explicit input path for ${name}`);
  data[name]=await readFile(path);assert.equal(createHash('sha256').update(data[name]).digest('hex'),pins[name]);
}
const files=JSON.parse(data.grants).map(g=>({...g,bytes:g.bytes===undefined?undefined:Uint8Array.from(g.bytes)}));
const compiler=await readFile(process.env.SODS_WASM);
const command=String.raw`printf '%s\n' "$1"; printf 'err:%s\n' "$1" >&2; printf 'post:%s\n' "$1"; exit 37`;
assert.equal(Buffer.byteLength(command),80);
for(const name of ['bash','busybox'])test(`packaged ${name}: same Image, fresh headless owners reuse actual compiled preparation`,async t=>{
  const translate=await open(compiler),source=data[name],copies=[],set=Uint8Array.prototype.set;
  let image;
  try {
    Uint8Array.prototype.set=function(bytes,at){
      if(bytes.buffer===source.buffer)copies.push([bytes.byteOffset-source.byteOffset,bytes.byteOffset-source.byteOffset+bytes.byteLength]);
      return set.call(this,bytes,at);
    };
    image=translate(source,{files});
  } finally {Uint8Array.prototype.set=set;}
  assert.equal(image.source.transferred,copies.reduce((n,[lo,hi])=>n+hi-lo,0));
  if(name==='bash'){
    assert.deepEqual(copies,[[0,64],[64,680],[680,85264],[86016,1154835],[1155072,1605924],[1609168,1667176]]);
    const trailer=new Uint8Array(source.length+32);trailer.set(source);trailer.fill(91,source.length);
    assert.deepEqual(translate(trailer,{files}).bytes,image.bytes);
  }
  const ph=Number(source.readBigUInt64LE(32)),count=source.readUInt16LE(56);
  let payload=0,bss=0;
  for(let i=0;i<count;i++){const at=ph+i*56;if(source.readUInt32LE(at)!==1)continue;const file=Number(source.readBigUInt64LE(at+32)),memory=Number(source.readBigUInt64LE(at+40));payload+=file;bss+=memory-file;}
  assert.equal(image.admission.elfBytes,source.length);assert.equal(image.admission.ownedElfCopiedBytes,0);
  assert.equal(image.admission.filePayloadCopiedBytes,payload);assert.equal(image.admission.declaredBssBytes,bss);
  if(name==='bash'){assert.equal(source.length,1668824);assert.equal(payload,1662943);assert.equal(bss,52232);}
  for(const key of ['initialStarts','initialFetchedBytes','initialDecoded','initialEmitted','initialGeneratedUnits'])assert.equal(image.admission[key],0);
  t.diagnostic(JSON.stringify({name,copies,source:image.source,admission:image.admission}));
  const originalInstance=WebAssembly.Instance,roots=[],bindings=[];
  t.mock.method(WebAssembly,'Instance',function(module,imports){
    const result=new originalInstance(module,imports);
    if(imports?.io&&result.exports.sods_run)roots.push(result.exports);
    if(imports?.engine)bindings.push({module,memory:imports.engine.memory});
    return result;
  });
  const compile=t.mock.method(WebAssembly,'compile',WebAssembly.compile);
  let previous,first,later=0;
  for(let owner=0;owner<6;owner++){
    const nonce=randomBytes(12).toString('hex'),argv=name==='bash'?['bash','--noprofile','--norc','-c',command,'sh',nonce]:['busybox','sh','-c',command,'sh',nonce];
    const native=spawnSync(paths[name],argv.slice(1),{argv0:argv[0],env:{},detached:true,timeout:3000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
    assert.equal(native.stdout.toString(),`${nonce}\npost:${nonce}\n`);assert.equal(native.stderr.toString(),`err:${nonce}\n`);
    const output=[[],[]],order=[],calls=compile.mock.callCount(),bound=bindings.length;
    const status=await run(image,(fd,b)=>{assert(fd===1||fd===2);output[fd-1].push(Buffer.from(b));order.push(fd);return b.length;},{argv,env:[],randomBytes:new Uint8Array(16)});
    assert.equal(status,37);assert.deepEqual(Buffer.concat(output[0]),native.stdout);assert.deepEqual(Buffer.concat(output[1]),native.stderr);assert.deepEqual(order,[1,2,1]);
    const e=roots.at(-1),work=i=>BigInt.asUintN(64,e.sods_work(i));
    const record={owner,retired:String(work(0)),fetched:String(work(1)),decoded:String(work(2)),compiledRetired:String(work(9)),executionUnits:String(work(10)),generatedUnits:String(work(20)),emitted:String(work(24)),bindings:bindings.length-bound,actualCompileCalls:compile.mock.callCount()-calls,publicWork:{...image.work}};
    assert.ok(work(9)>0n);assert.equal(work(26),0n);t.diagnostic(JSON.stringify(record));
    if(owner){
      // A start can still earn its first region in a later process. No
      // process repeats a translation or a decode that an earlier one kept.
      // A region at a new place can have the code of a module that exists.
      later+=Math.max(record.actualCompileCalls,Number(work(20)));
      assert.equal(image.work.decoded,previous.publicWork.decoded);
      // CPUID and the control-word loads have no shared form, and another
      // argument can lead to a start or two that no process has seen.
      assert(work(2)<=8n);
      assert.equal(record.retired,previous.retired);assert.equal(record.executionUnits,previous.executionUnits);
      assert.notEqual(roots[0].memory,e.memory);
      const known=new Set(bindings.slice(0,bound).map(b=>b.module));
      const fresh=new Set(bindings.slice(bound).map(b=>b.module).filter(m=>!known.has(m)));
      assert(fresh.size<=record.actualCompileCalls);
    } else first=record.actualCompileCalls;
    previous=record;
  }
  // Every start that one process earns serves the ones after it.
  assert(later<first,`${later} later translations after ${first}`);
  assert.equal(previous.actualCompileCalls,0);assert.equal(previous.generatedUnits,'0');
});
