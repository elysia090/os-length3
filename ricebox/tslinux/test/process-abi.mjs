// A real musl POSIX caller and the original Ricebox Bash, not simulated
// syscall results. Verify OS outcomes and raw wait status on every route.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {grantProgram} from './grant-program.mjs';
import {withOriginalWorker} from './original-worker.mjs';

const [cc,bashFile]=process.argv.slice(2);
if(!cc||!bashFile||!process.env.SODS_WASM)throw Error('Usage: SODS_WASM=… node process-abi.mjs MUSL_CC ORIGINAL_BASH');
const dir=mkdtempSync(join(tmpdir(),'file-abi-')),base=fileURLToPath(new URL('./fixtures/process-abi/',import.meta.url));
const sha=bytes=>createHash('sha256').update(bytes).digest('hex');
function command(bin,args) {
  const r=spawnSync(bin,args,{encoding:'utf8',timeout:20000});
  assert.ifError(r.error);assert.equal(r.signal,null);assert.equal(r.status,0,r.stderr);return r.stdout;
}
try {
  const elf=join(dir,'client'),bashPath=join(dir,'bash');
  const bash=new Uint8Array(readFileSync(bashFile));
  assert.equal(sha(bash),'b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f','not the original Ricebox Bash');
  writeFileSync(bashPath,bash,{mode:0o555}); // the input need not have a host execute bit
  // Give GNU as a stable object identity, rather than the driver's random
  // intermediate filename in the unstripped ELF symbol string table.
  const objects=['client.c','context.S','disposition.c','descriptor.c'].map(name=>{
    const output=join(dir,name.slice(0,-2)+'.o');
    command(cc,['-Os','-Wall','-Wextra','-Werror','-c',join(base,name),'-o',output]);
    return output;
  });
  command(cc,['-static','-no-pie','-Wl,--build-id=none',...objects,'-o',elf]);
  const native=JSON.parse(command('python3',[join(base,'native.py'),elf,bashPath,dir]));
  const compiler=new Uint8Array(readFileSync(process.env.SODS_WASM)),client=new Uint8Array(readFileSync(elf));
  const p='/usr/bin/process-abi',sh='/bin/bash',r='/work/receiver',s='/work/sender',page='/work/two-pages';
  const profiles=new Map([['client',{path:p,input:'client',bytes:client,digest:sha(client)}],['bash',{path:sh,input:'bash',bytes:bash,digest:sha(bash)}]]);
  const common={staticMain:true,rawWait:true,observeAbi:true,directories:['/work']};
  const cases={
    normal:{argv:[p,'normal',page],stdin:[97,98,99],descriptorFixture:true,
      dataFiles:[{path:page,bytes:[...new Uint8Array(4096),...Buffer.from('mapped!')]}]},
    pair:{argv:[p,'receive',r,s],pair:{argv:[p,'send',r,s]},pairAfterSyscall:271,afterPair:{argv:[p,'retired',r,s]}},
    busy:{argv:[p,'busy',r,s],pair:{argv:[p,'send',r,s]},pairAfterSyscall:'timeslice',pairAfterFile:r},
    fatal:{argv:[p,'hold'],pair:{argv:[p,'term']}},
    explicit:{argv:[p,'exit143']},dup:{argv:[p,'dup'],stdin:[65,66]},
    created:{argv:[p,'created','/work/a','/work/b','/work/c'],ownedDirectory:'/work',credentials:{uid:1000,gid:1000}},
    redirect:{argv:[sh,'--noprofile','--norc','-c',String.raw`trap 'printf "caught\n" >&2' USR2; printf 'start\n'; kill -USR2 "$$"; printf 'end\n'; exit 72`],env:['LC_ALL=C','PATH=/bin']},
    disposition:{argv:[p,'disposition']}, waitDisposition:{argv:[p,'wait-disposition']},
    waitOrder:{argv:[p,'wait-order']}, init:{argv:[p,'init-default']},
    shell:{argv:[sh,'--noprofile','--norc','-c','trap "echo bash-signal" USR1; kill -USR1 "$$"; echo after; exit 37'],env:['LC_ALL=C','PATH=/bin']},
  };
  const expected={normal:[37<<8],pair:[38<<8,39<<8],busy:[40<<8,39<<8],fatal:[0,15],explicit:[143<<8],dup:[49<<8],created:[50<<8],redirect:[72<<8],disposition:[47<<8],waitDisposition:[48<<8],waitOrder:[53<<8],init:[18<<8],shell:[37<<8]};
  assert.equal(native.blockedAt,271);
  assert.deepEqual(native.created.stdout,[13,106,13,106,0,106]);
  assert.deepEqual([Buffer.from(native.redirect.stdout).toString(),Buffer.from(native.redirect.stderr).toString()],['start\nend\n','caught\n']);
  assert.deepEqual(native.disposition.stdout,[
    ...Array(9).fill([1,0,0,0,0]).flat(), // SIG_IGN or an ignored default
    1,1,1,1,0, 1,1,1,2,0, 1,1,2,1,2,   // non-ignored default retained both queues
  ]);
  assert.deepEqual(native.waitOrder.stdout,[
    0,0,0,0,1, 1,1,1,0,1, 1,1,2,1,1, 1,1,1,0,1, 1,1,2,1,1,
  ]); // process priorities, vs a thread-pending ignored signal selected first
  assert.deepEqual(native.waitDisposition.stdout,[1,0,0,1,0, 1,1,1,1,0, 1,0,0,1,0]);
  function verify(name,got) {
    const rows=got.results??[got],ref=Array.isArray(native[name])?native[name]:[native[name]];
    assert.deepEqual(ref.map(r=>r.status),expected[name]);
    if(rows.length===2)assert.deepEqual([got.live,got.backings,got.pids],[2,2,2]);
    if(name==='pair'){
      assert.deepEqual([got.lastPid,got.totalBackings],[3,3]);
      const {calls,...io}=got.after;assert.deepEqual(io,native.after);assert.equal(io.status,46<<8);
      assert.equal(calls.filter(c=>c.number===62&&c.args[1]==='0'&&c.result==='-3').length,2);
    }
    const seen=[];
    for(const [i,row] of rows.entries()){
      const {calls,parentSlots,...io}=row;assert.deepEqual(io,ref[i],name+' Linux stdout/stderr/open offsets/wait');
      if(parentSlots)assert.deepEqual(parentSlots,[true,true]); // close and CLOEXEC did not retire the parent's slots
      for(const call of calls)assert.equal(call.args.length,6);
      const matches=(nr,predicate)=>calls.some(c=>c.number===nr&&predicate(c));
      if(name==='normal'){
        assert(matches(9,c=>c.args[1]==='4096'&&c.args[2]==='1'&&(BigInt(c.args[3])&2n)!==0n&&BigInt(c.args[4])>=3n&&c.args[5]==='4096'&&BigInt(c.result)>0n));
        assert(matches(0,c=>c.args[2]==='8'&&c.result==='3'));
        assert(matches(0,c=>c.args[0]==='0'&&c.args[2]==='1'&&c.result==='0'));
        assert(matches(0,c=>c.args[0]==='12'&&c.result==='-9'));
        assert(matches(17,c=>BigInt.asIntN(64,BigInt(c.args[3]))===-1n&&c.result==='-22'));
        assert(matches(127,c=>c.result==='0'));assert(matches(15,c=>c.transferred));
        assert(matches(234,c=>c.args[2]==='12'&&c.transferred));
      }
      if(name==='pair'&&i===0)assert(matches(271,c=>c.args[1]==='0'&&c.args[4]==='8'&&c.result==='-4'&&c.transferred));
      if((name==='pair'||name==='busy')&&i===1)assert(matches(62,c=>c.args[0]==='1'&&c.args[1]==='10'&&c.result==='0'));
      if(name==='redirect')assert(matches(33,c=>c.result==='1'));
      if(name==='dup'){assert(matches(33,c=>c.args[0]==='40'&&c.args[1]==='40'&&c.result==='40'));assert(matches(33,c=>c.result==='-9'));}
      if(name==='shell')assert(matches(15,c=>c.transferred));
      seen.push({status:io.status,stdout:Buffer.from(io.stdout).toString(),stderr:Buffer.from(io.stderr).toString(),offsets:io.offsets,stdinOffset:io.stdinOffset,
        ...(parentSlots?{inheritedOffset:io.inheritedOffset,parentSlots}:{}),matchedSyscalls:[...new Set(calls.map(c=>c.number))]});
    }
    return seen;
  }
  const node={},worker={};
  await withOriginalWorker(compiler,{client,bash},async(execute,chromium)=>{
    for(const [name,options] of Object.entries(cases)){
      const {bytes,...meta}=profiles.get(name==='shell'||name==='redirect'?'bash':'client');
      const desc={...common,...options,path:meta.path,names:[meta]};
      node[name]=verify(name,await grantProgram({...desc,compiler,objects:[{...meta,bytes}]}));
      const result=await execute(desc);assert.ok(!result.error,result.error);
      worker[name]=verify(name,result.result);
    }
    console.log(JSON.stringify({compiler:sha(compiler),bash:sha(bash),posix:sha(client),chromium,native,node,worker}));
  });
} finally {rmSync(dir,{recursive:true,force:true});}
