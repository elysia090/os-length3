// Existing materialized root (no published AOT inventory). This test does not
// substitute demand translation for canonical-aot-v1 or start a TSLinux box.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync,spawnSync} from 'node:child_process';
import {createHash,randomBytes} from 'node:crypto';
import {chmodSync,mkdirSync,mkdtempSync,readFileSync,renameSync,rmSync,writeFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {zstdCompressSync} from 'node:zlib';
import {openDistribution,visitDistributionAssets} from '../../deployment/local.ts';
import {compilerCode} from '../compiler-code.ts';
import {prepareStagedFile} from '../../runtime/packed-file.ts';
import {Description,File,FdTable} from '../../../tslinux/files.ts';
import {checkStagedWorker} from '../../verification/test/file-commands/staged-worker.mjs';

const digest=(bytes:Uint8Array)=>createHash('sha256').update(bytes).digest('hex');

test('a real source-layer archive retains the original ELF and matching compiler for an offline consumer',async t=>{
  const consumer=process.env.SODS_INSTALLED_CONSUMER, compiled=process.env.SODS_WASM, zstd=process.env.RICEBOX_ZSTD_SOURCE;
  assert.ok(consumer && compiled,'requires the separately installed Sods npm tarball and its source build');
  assert.ok(zstd,'requires the pinned official zstd source archive');
  const resolvePackage=createRequire(join(resolve(consumer),'package.json')).resolve;
  const {open,run}=await import(pathToFileURL(resolvePackage('sods')).href);
  const compiler=readFileSync(resolvePackage('sods/compiler.wasm'));
  assert.equal(digest(compiler),digest(readFileSync(compiled)));
  assert.strictEqual(compilerCode(compiler),compiler,'the actual SDK release compiler has no custom sections: zero extra output buffer');
  const work=mkdtempSync(join(tmpdir(),'ricebox-source-'));
  t.after(()=>rmSync(work,{recursive:true,force:true}));
  const tree=join(work,'root'),out=join(work,'publish'),name='proof',elf=join(tree,'usr/bin',name);
  mkdirSync(join(tree,'etc'),{recursive:true});mkdirSync(join(tree,'usr/bin'),{recursive:true});
  writeFileSync(join(tree,'etc/os-release'),'NAME=proof\nVERSION_ID=0.0.1\n');
  // Model the declared ordinary package modes, not the test author's umask.
  // The producer must preserve these modes, never manufacture permissions.
  for (const dir of [tree,join(tree,'etc'),join(tree,'usr'),join(tree,'usr/bin')]) chmodSync(dir,0o755);
  chmodSync(join(tree,'etc/os-release'),0o644);
  const nonce=randomBytes(8).toString('hex');
  // Pinned checked-in C and a fresh runtime argument, no generated source.
  const c=fileURLToPath(new URL('../../verification/test/file-commands/ordinary.c',import.meta.url));
  execFileSync(process.env.CC ?? 'cc',['-O2','-std=c17','-nostdlib','-static','-no-pie','-fno-pie','-fno-stack-protector',
    '-fno-asynchronous-unwind-tables','-Wl,--build-id=none,-e,_start','-o',elf,c]);
  chmodSync(elf,0o755);
  const native=spawnSync(elf,[nonce],{timeout:2000});
  assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
  assert.deepEqual(native.stdout,Buffer.from(nonce));assert.deepEqual(native.stderr,Buffer.from([255,0]));
  const packed=zstdCompressSync(execFileSync('tar',['--sort=name','--mtime=@0','--owner=0','--group=0','--numeric-owner','--format=ustar','-C',work,'-cf','-','root']));
  const rootDigest=digest(packed), archive=join(work,'proof-0.0.1-x86_64-'+rootDigest+'.tar.zst');
  writeFileSync(archive,packed);
  // The actual distributor builds the compiler, composes Muk, and publishes a
  // real release tree. Source-only is selected in advance, never after AOT fails.
  const command=fileURLToPath(new URL('../distribution.sh',import.meta.url));
  const env={...process.env,SODS_BUILD:join(work,'compiler build')};
  execFileSync('sh',[command,archive,out,'--source-only','--pack-codec-source',zstd],{cwd:work,env,timeout:30000});
  // Same input and toolchain, entirely different compiler/codec/Muk/asset
  // directories. Compare every named stored byte, not just a build log count.
  const independent=join(work,'separate');
  const independentEnv={...env,SODS_BUILD:join(work,'separate compiler'),CARGO_TARGET_DIR:join(work,'separate-target')};
  execFileSync('sh',[command,archive,independent,'--source-only','--pack-codec-source',zstd],{cwd:work,env:independentEnv,timeout:45000});
  const inventory=(dir:string)=>{
    const rows:string[]=[];
    visitDistributionAssets(dir,{},(path,bytes)=>rows.push(path+' '+bytes.length+' '+digest(bytes)));
    return rows.sort();
  };
  const assets=inventory(out);assert.equal(assets.length,9);assert.deepEqual(inventory(independent),assets);
  const prior=readFileSync(join(out,'webroot.json'));
  const shortArchive=join(work,'short-zstd.tar.gz');writeFileSync(shortArchive,readFileSync(zstd).subarray(0,512));
  const wrongCodec=spawnSync('sh',[command,archive,out,'--source-only','--pack-codec-source',shortArchive],
    {cwd:work,env,timeout:20000,encoding:'utf8'});
  assert.ifError(wrongCodec.error);assert.notEqual(wrongCodec.status,0);assert.match(wrongCodec.stderr,/checksum did NOT match|checksum.*failed/i);
  assert.deepEqual(readFileSync(join(out,'webroot.json')),prior);
  const missing=spawnSync('sh',[command,archive,out],{cwd:work,env,timeout:15000,encoding:'utf8'});
  assert.ifError(missing.error);assert.notEqual(missing.status,0);
  assert.match(missing.stderr,/whole-program.*explicit --sods/i);
  assert.deepEqual(readFileSync(join(out,'webroot.json')),prior,'a failed default deploy cannot replace a source generation');
  const web=openDistribution(out);
  try {
    web.checkAll();
    assert.equal(web.about.sha256,rootDigest);assert.equal(web.index.sha256,rootDigest);
    assert.equal(web.index.execution,undefined);assert.deepEqual(web.index.translations,[]);
    assert.equal(web.index.translator.name,'sods');
    const fromLayers=web.blob(web.index.translator);
    assert.equal(digest(fromLayers),web.index.translator.wasm);assert.deepEqual(fromLayers,compiler);
    const inode=web.index.files.find(f=>f.path==='/usr/bin/proof');
    assert.ok(inode);assert.equal(inode.mode&0o111,0o111);
    const staged=web.index.originalFileCodec;assert.ok(staged);
    assert.ok(!inode.raw,'real producer must compress this executable');
    const notice=readFileSync(join(out,staged.license.path));
    assert.deepEqual(notice,execFileSync('tar',['-xOf',zstd,'zstd-'+staged.version+'/LICENSE']));
    assert.equal(digest(notice),staged.license.sha256);
    const sdk=readFileSync(fileURLToPath(new URL('../codec/wasi-sdk-34.NOTICES',import.meta.url)));
    assert.equal(digest(sdk),staged.sdkNotice.sha256);assert.deepEqual(readFileSync(join(out,staged.sdkNotice.path)),sdk);
    for(const asset of [staged.license,staged.sdkNotice]){
      const path=join(out,asset.path),original=readFileSync(path),moved=join(work,'held-notice');
      renameSync(path,moved);
      try {assert.throws(()=>visitDistributionAssets(out,{},()=>{}),e=>(e as NodeJS.ErrnoException).code==='ENOENT');}
      finally {renameSync(moved,path);}
      const damaged=Buffer.from(original);damaged[0]!^=1;writeFileSync(path,damaged);
      try {assert.throws(()=>visitDistributionAssets(out,{},()=>{}),/wrong digest/);}
      finally {writeFileSync(path,original);}
    }
    const expectedCodec=process.env.RICEBOX_PACK_CODEC;assert.ok(expectedCodec);
    assert.deepEqual(readFileSync(join(out,staged.module.path)),readFileSync(expectedCodec));
    const original=web.read(inode);assert.deepEqual(original,readFileSync(elf));
    const runFile=await prepareStagedFile({about:web.about,index:{bytes:readFileSync(join(out,web.about.index.path)),sha256:web.about.index.sha256},
      program:'/usr/bin/proof',sourceSha256:digest(original),
      read:async asset=>readFileSync(join(out,asset.path)),
      range:async(name,at,len)=>web.readRange(name,at,len,Buffer.alloc(len))});
    const fds=new FdTable(),stdout=new File(),stderr=new File();
    try {
      fds.install(new Description('file',{node:stdout,flags:1}),{fd:1});
      fds.install(new Description('file',{node:stderr,flags:1}),{fd:2});
      assert.equal(await runFile(fds,{argv:['/usr/bin/proof',nonce]}),native.status);
      assert.deepEqual(Buffer.from(stdout.bytes()),native.stdout);assert.deepEqual(Buffer.from(stderr.bytes()),native.stderr);
    } finally {fds.letGo();}
    const receipt=await checkStagedWorker({directory:out,argument:nonce,program:'/usr/bin/proof',sourcePin:digest(original),
      status:native.status,stdout:native.stdout,stderr:native.stderr});
    console.log(JSON.stringify({...receipt, twoCleanBuilds:true, identicalStoredAssets:assets.length}));
    const image=(await open(fromLayers))(original), streams:Buffer[][]=[[],[]];
    const status=await run(image,(fd:number,bytes:Uint8Array)=>{
      assert.ok(fd===1 || fd===2);streams[fd-1]!.push(Buffer.from(bytes));return bytes.length;
    },{argv:['proof',nonce],env:[]});
    assert.equal(status,native.status);
    assert.deepEqual(Buffer.concat(streams[0]!),native.stdout);assert.deepEqual(Buffer.concat(streams[1]!),native.stderr);
  } finally {web.close();}
});
