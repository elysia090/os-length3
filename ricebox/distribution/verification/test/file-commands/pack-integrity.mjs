// No registry or historical runtime. Each damaged-input case exercises the
// public admission call with declared ordinary file bytes and a fixed range trace.
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {gzipSync,zstdCompressSync} from 'node:zlib';
import {packOf} from '../../../format/pack.ts';
import {preparePackedFile,prepareStagedFile} from '../../../runtime/packed-file.ts';
import {openPackCodec} from '../../../runtime/pack-codec.ts';
import {FdTable} from '../../../../tslinux/files.ts';

const sum=bytes=>createHash('sha256').update(bytes).digest();
const hex=bytes=>sum(bytes).toString('hex'), identity=bytes=>({bytes,sha256:hex(bytes)});
const compiler=identity(readFileSync(process.env.SODS_WASM));
const codec=identity(readFileSync(process.env.RICEBOX_PACK_CODEC));
const work=mkdtempSync(join(tmpdir(),'original-integrity-'));
try {
  // Ordinary minimal Linux executable with a status the harness cannot mistake for zero.
  writeFileSync(join(work,'guest.s'),'.global _start\n.text\n_start: mov $60,%eax; mov $37,%edi; syscall\n');
  execFileSync('as',['--64','-o','guest.o','guest.s'],{cwd:work});
  execFileSync('ld',['--build-id=none','-o','guest','guest.o'],{cwd:work});
  const native=spawnSync(join(work,'guest'),[],{env:{},timeout:3000});
  assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
  const original=readFileSync(join(work,'guest')), frame=zstdCompressSync(original), version='0.0.1', program='/bin/proof';
  const compressedCompiler=gzipSync(compiler.bytes), desc=bytes=>({path:'blobs/'+hex(bytes)+'.bin',sha256:hex(bytes),size:bytes.length});
  const stagedTools={translator:{name:'sods',version,wasm:compiler.sha256,bytes:compiler.bytes.length,...desc(compressedCompiler)},
    originalFileCodec:{name:'zstd',version:'1.5.7',sdk:'wasi-sdk-34',sourceSha256:'eb33e51f49a15e023950cd7825ca74a4a2b43db8354825ac24fc1b7ee09e6fa3',module:desc(codec.bytes),license:desc(Buffer.from('test notice')),sdkNotice:desc(Buffer.from('test SDK notice'))}};
  const make=(knobs={})=>{
    const member=knobs.member ?? (knobs.raw?original:frame), pack=packOf([member],sum);
    // The source-only profile does not read another program's compiled inventory.
    const index={name:'file-proof',version,sha256:hex(original),codec:'zstd',
      packs:[{owner:'local',name:pack.name,bytes:pack.bytes.length}],dirs:[{path:'/bin',mode:0o755}],links:[],
      files:[{path:program,mode:knobs.mode??0o755,size:knobs.size??original.length,pack:0,at:pack.at[0],len:member.length,...(knobs.raw&&{raw:true})}],
      translations:[],...(knobs.staged ? stagedTools : {})};
    const stored=identity(Buffer.from(JSON.stringify(index))), calls=[];
    const about={version,sha256:index.sha256,index:{sha256:stored.sha256,path:'index-'+stored.sha256+'.json',size:stored.bytes.length}};
    return {calls,member,pack,request:{about,index:stored,compiler,codec,program,sourceSha256:hex(original),
      range:async(name,at,len)=>{calls.push([at,len]);assert.equal(name,pack.name);
        const exact=Buffer.from(pack.bytes.slice(at,at+len));
        if(knobs.truncate===at)return exact.subarray(0,exact.length-1);
        if(knobs.damage===at)exact[0]^=1;
        return exact;
      }}};
  };
  await test('same native executable runs twice from raw or compressed authenticated bytes; no refetch',async()=>{
    for(const raw of [false,true]){
      const {request,calls,member}=make({raw});if(raw)delete request.codec;
      const run=await preparePackedFile(request),fd=new FdTable();
      try {assert.equal(await run(fd),37);assert.equal(await run(fd),37);}
      finally {fd.letGo();}
      assert.deepEqual(calls,[[0,32],[32,member.length]]);
    }
  });
  await test('unmatched index, authority, compiler, missing codec and size cap stop before file range reads',async()=>{
    for(const [knobs,edit,reason] of [
      [{}, r=>{r.index={...r.index,sha256:'0'.repeat(64)}},/index identity/],
      [{}, r=>{r.index={...r.index,bytes:Uint8Array.from(r.index.bytes)};r.index.bytes[0]^=1},/release index digest/],
      [{mode:0o644},()=>{},e=>Number.isInteger(e.errno)],
      [{},r=>{r.compiler={...r.compiler,sha256:'0'.repeat(64)}},/compiler digest/],
      [{},r=>{delete r.codec},/requires a pinned/],
      [{},r=>{r.maxMemberBytes=64},/outside configured size/],
      [{size:(64<<20)+1},()=>{},/outside configured size/],
    ]){
      const {request,calls}=make(knobs);edit(request);await assert.rejects(preparePackedFile(request),reason);assert.deepEqual(calls,[]);
    }
    const {request,calls}=make();await assert.rejects(prepareStagedFile({...request,read:()=>{throw Error('unexpected tool read')}}),/does not declare/);assert.deepEqual(calls,[]);
  });
  await test('only a verified complete table admits a member; bytes, exact expansion and code identities are checked',async()=>{
    for(const [knobs,edit,reason,n] of [
      [{truncate:0},()=>{},/range length/,1],[{damage:0},()=>{},/does not begin/,1],
      [{truncate:32},()=>{},/range length/,2],[{damage:32},()=>{},/not the file/,2],
      [{member:frame.subarray(0,frame.length-1)},()=>{},/zstd output/,2],
      [{member:Buffer.from('not a zstd frame')},()=>{},/zstd output/,2],
      [{size:original.length-1},()=>{},/zstd output/,2],[{size:original.length+1},()=>{},/zstd output/,2],
      [{},r=>{r.codec={...r.codec,sha256:'0'.repeat(64)}},/pack codec digest/,2],
      [{},r=>{r.sourceSha256='0'.repeat(64)},/original executable digest/,2],
    ]){
      const {request,calls,member}=make(knobs);edit(request);await assert.rejects(preparePackedFile(request),reason);
      assert.deepEqual(calls,[[0,32],[32,member.length]].slice(0,n));
    }
  });
  await test('staged tools: a raw program reads only the compiler; a compressed program opens the one declared codec once',async()=>{
    for(const raw of [true,false]){
      const {request,calls,member}=make({raw,staged:true}),read=[];
      const run=await prepareStagedFile({...request,read:async asset=>{
        read.push(asset.sha256);
        if(asset.sha256===stagedTools.translator.sha256)return compressedCompiler;
        assert.equal(asset.sha256,codec.sha256);return codec.bytes;
      }});
      const fds=new FdTable();try {assert.equal(await run(fds),37);assert.equal(await run(fds),37);}finally{fds.letGo();}
      assert.deepEqual(read,raw?[stagedTools.translator.sha256]:[stagedTools.translator.sha256,codec.sha256]);
      assert.deepEqual(calls,[[0,32],[32,member.length]]);
    }
    const {request,calls}=make({staged:true});
    request.compiler={...request.compiler,sha256:'0'.repeat(64)};
    await assert.rejects(preparePackedFile(request),/do not match the producing release/);assert.deepEqual(calls,[]);
    const bad=Uint8Array.from(compressedCompiler);bad[bad.length-1]^=1;
    await assert.rejects(prepareStagedFile({...request,read:async()=>bad}),/stored userspace compiler digest/);assert.deepEqual(calls,[]);
  });
  await test('the upstream decoder returns independent exact buffers and keeps the original expected codec pin',async()=>{
    const decode=await openPackCodec(codec), first=decode(frame,original.length), second=decode(frame,original.length);
    second[0]^=1;assert.deepEqual(Buffer.from(first),original);
    assert.throws(()=>decode(frame,(64<<20)+1),/outside configured size/);
    const {request}=make();request.codec={...codec,sha256:'0'.repeat(64)};
    const prepare=preparePackedFile(request);request.codec.sha256=codec.sha256;
    await assert.rejects(prepare,/pack codec digest/);
  });
} finally {rmSync(work,{recursive:true,force:true});}
