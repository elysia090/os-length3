// The archive, not the checkout, supplies both the compiler and JS at runtime.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync, spawnSync} from 'node:child_process';
import {copyFileSync, existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {createHash, randomBytes} from 'node:crypto';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';

const hash=b=>createHash('sha256').update(b).digest('hex');
test('offline installed Sods executes the same original ELF in Node and a real Node Worker',()=>{
  const build=resolve(process.env.SODS_PACKAGE_DIR);
  const {name,version}=JSON.parse(readFileSync(new URL('../../package.json',import.meta.url),'utf8'));
  const tarball=join(build,name+'-'+version+'.tgz');
  const work=mkdtempSync(join(tmpdir(),'sods-install-'));
  try {
    // Optional reproducible cross-version gate uses the actual prior SDK34
    // compiler, not a constructed or malformed module missing all exports.
    const previous=process.env.SODS_PREVIOUS_COMPILER;
    if(previous) {
      const raw=readFileSync(previous),module=new WebAssembly.Module(raw);
      assert.equal(hash(raw),'bd94f6757442e1a1dc8850f47879508910e55cbbeb0151ada1335d8f87288e99');
      assert(WebAssembly.Module.exports(module).some(e=>e.name==='mappedBlock'&&e.kind==='function'));
      const out=join(work,'wrong-package');
      const failed=spawnSync(process.execPath,[fileURLToPath(new URL('./pack.mjs',import.meta.url)),previous,out],{encoding:'utf8'});
      assert.ifError(failed.error);assert.equal(failed.status,1);assert.match(failed.stderr,/Incompatible Sods mapped compiler: missing function export "mappedProof"/);
      assert.equal(existsSync(join(out,name+'-'+version+'.tgz')),false);
    }
    const fresh=join(work,'consumer');mkdirSync(fresh);
    copyFileSync(new URL('./installed-mapped.mjs',import.meta.url),join(fresh,'installed-mapped.mjs'));
    writeFileSync(join(fresh,'package.json'),'{"private":true,"type":"module"}\n');
    execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund',tarball],
      {cwd:fresh,env:{...process.env,npm_config_cache:join(work,'empty-cache')},timeout:15000});
    const installed=createRequire(join(fresh,'package.json'));
    assert.equal(hash(readFileSync(installed.resolve('sods/compiler.wasm'))),hash(readFileSync(join(build,'sods.wasm'))));
    for(const name of ['index.mjs','launch.mjs','image.mjs','write-ticket.mjs','write-ticket.d.mts'])
      assert.equal(hash(readFileSync(join(dirname(installed.resolve('sods')),name))),hash(readFileSync(new URL('../../src/'+name,import.meta.url))));
    const base=resolve(dirname(installed.resolve('sods')),'..');
    for (const file of ['userspace.mjs','userspace.d.mts']) {
      assert.equal(hash(readFileSync(join(base,file))), hash(readFileSync(new URL('../../'+file,import.meta.url))));
      assert.equal(existsSync(join(base,'src',file)),false,'the private path is not shipped as an alias');
    }
    const nonce=randomBytes(8).toString('hex'), input=join(work,'guest');
    const assembly=[
      '.global _start','.text','_start: mov handler_cell(%rip),%r11; call *%r11',
      'mov $60,%eax; mov $37,%edi; syscall',
      'handler: mov $1,%eax; mov $1,%edi; lea message(%rip),%rsi; mov $16,%edx; syscall',
      'mov $1,%eax; mov $2,%edi; lea err(%rip),%rsi; mov $3,%edx; syscall; ret',
      '.section .rodata','message: .ascii "'+nonce+'"','err: .byte 0,255,10',
      '.balign 8','handler_cell: .quad handler','',
    ].join('\n');
    writeFileSync(input+'.s',assembly);
    execFileSync('as',['--64',input+'.s','-o',input+'.o']);
    execFileSync('ld',['--build-id=none','-o',input,input+'.o']);
    const native=spawnSync(input,[],{cwd:fresh,timeout:2000});
    assert.equal(native.error,undefined);assert.equal(native.signal,null);assert.equal(native.status,37);
    assert.deepEqual(native.stdout,Buffer.from(nonce));assert.deepEqual(native.stderr,Buffer.from([0,255,10]));
    writeFileSync(join(fresh,'run.mjs'),[
      "import {readFileSync} from 'node:fs'; import {once} from 'node:events';",
      "import {isMainThread,Worker,parentPort} from 'node:worker_threads'; import {createImageCompiler,createFixedImageCompiler,createElfRunner,runImage} from 'sods';",
      "const {writeTicket}=await import('sods/write-ticket');",
      "const ticket=writeTicket(), peer=writeTicket(ticket.buffer);",
      "if(!peer.reply(3) || ticket.wait()!==3 || ticket.cancel()) throw Error('installed transport ticket');",
      "const [file]=process.argv.slice(2);",
      "const compiler=readFileSync(new URL(import.meta.resolve('sods/compiler.wasm'))), compile=await createImageCompiler(compiler);",
      "const image=compile(readFileSync(file)), streams=[[],[]];",
      "const status=await runImage(image,(fd,bytes)=>{streams[fd-1].push(Buffer.from(bytes));return bytes.length;},{argv:['guest']});",
      "const fixed=(await createFixedImageCompiler(compiler))(readFileSync(file)), runElf=await createElfRunner(compiler);",
      "for(const launch of [write=>runImage(fixed,write,{argv:['guest']}),write=>runElf(readFileSync(file),write,{argv:['guest']})]){",
      " const out=[[],[]]; const exit=await launch((fd,b)=>{out[fd-1].push(Buffer.from(b));return b.length;});",
      " if(exit!==status||out.some((seq,i)=>!Buffer.concat(seq).equals(Buffer.concat(streams[i]))))throw Error('public launch paths disagree');}",
      "const own={status,stdout:Buffer.concat(streams[0]).toString('hex'),stderr:Buffer.concat(streams[1]).toString('hex'),units:image.work.units};",
      "const {installedMapped}=await import('./installed-mapped.mjs');",
      "own.mapped=await installedMapped(readFileSync(new URL(import.meta.resolve('sods/compiler.wasm'))),readFileSync(file));",
      "const {openUserspace,startUserspace,openMapped}=await import('sods/userspace');",
      "if(process.env.SODS_PREVIOUS_COMPILER){const {default:assert}=await import('node:assert/strict'),raw=readFileSync(process.env.SODS_PREVIOUS_COMPILER);",
      " for(const input of [raw,new WebAssembly.Module(raw)])await assert.rejects(openMapped(input),/Incompatible Sods mapped compiler: missing function export \"mappedProof\"/);}",
      "const user=(await openUserspace(readFileSync(new URL(import.meta.resolve('sods/compiler.wasm')))))(readFileSync(file));",
      "const external=[[],[]]; let stop=await startUserspace(user,{argv:['guest']});",
      "while(stop.kind!=='exit'){if(stop.kind==='need-code'){stop=await stop.resume();continue;}",
      " const [fd,ptr,len]=stop.args;if(stop.number===1n&&(fd===1n||fd===2n)){external[Number(fd)-1].push(Buffer.from(stop.memory.copyIn(ptr,Number(len))));stop=stop.resume(len);}",
      " else if(stop.number===60n)stop=stop.exit(Number(fd&255n));else throw Error('unexpected guest syscall');}",
      "own.external={status:stop.status,stdout:Buffer.concat(external[0]).toString('hex'),stderr:Buffer.concat(external[1]).toString('hex')};",
      "if(!isMainThread) parentPort.postMessage(own);",
      "else {const child=new Worker(new URL(import.meta.url),{argv:[file]}); const finished=once(child,'exit');",
      "const [remote]=await once(child,'message'); if((await finished)[0]!==0)throw Error('worker did not exit cleanly');",
      "console.log(JSON.stringify([own,remote]));}",
    ].join('\n'));
    const result=execFileSync(process.execPath,['--no-experimental-strip-types','run.mjs',input],
      {cwd:fresh,encoding:'utf8',timeout:8000});
    const want={status:native.status,stdout:native.stdout.toString('hex'),stderr:native.stderr.toString('hex'),units:1,
      external:{status:native.status,stdout:native.stdout.toString('hex'),stderr:native.stderr.toString('hex')}};
    want.mapped=want.external;
    assert.deepEqual(JSON.parse(result),[want,want]);
  } finally {rmSync(work,{recursive:true,force:true});}
});
