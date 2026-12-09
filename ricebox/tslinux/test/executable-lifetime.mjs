import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {readFileSync,mkdtempSync,rmSync,mkdirSync,writeFileSync,symlinkSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {resolve,join,dirname} from 'node:path';
import {lifetimeProgram} from './lifetime-program.mjs';
import {withOriginalWorker} from './original-worker.mjs';
const [jqName,musl,libcFile]=process.argv.slice(2);
if(!jqName||!musl||!libcFile||!process.env.SODS_WASM)throw Error('Expected original jq, musl compiler and pinned original musl libc');
const jq=resolve(jqName),compiler=new Uint8Array(readFileSync(process.env.SODS_WASM));
const sha=b=>createHash('sha256').update(b).digest('hex');
const bytes=new Uint8Array(readFileSync(jq)),digest=sha(bytes);
assert.equal(digest,'457848aca4c3278e5bbe83f979c8c735e7fac45b4291bc93c75c0579f24b46cf');
const scenarios=[20,21].map(value=>{
  const input=JSON.stringify({value})+'\n',p=spawnSync(jq,['.value + 17'],{input,encoding:'utf8',env:{LC_ALL:'C'}});
  assert.ifError(p.error);assert.equal(p.status,0);assert.equal(p.stderr,'');assert.equal(p.stdout,(value+17)+'\n');
  return {status:0,stdout:p.stdout,stderr:p.stderr,offsets:[input.length,p.stdout.length,0]};
});
const desc={scenario:'relocate',names:[{path:'/usr/bin/study',input:'jq',digest}]};
function verify({samples,refused,fresh,bindings,cache}) {
  assert.deepEqual(samples.map(s=>s.run),[scenarios[0],scenarios[1],scenarios[0],scenarios[1]]);
  assert.equal(refused,13);assert.deepEqual(fresh,scenarios[0]);
  assert.equal(bindings.length,5);assert.equal(bindings[0],bindings[1]);assert.equal(bindings[2],bindings[3]);assert.equal(bindings[2]-bindings[0],0x400000);
  for(const s of samples)assert.equal(s.relative.count,1264);
  assert.deepEqual(samples.map(s=>s.relative),Array(4).fill(samples[0].relative));
  for(const [a,b] of [[samples[0].cache,samples[1].cache],[samples[2].cache,samples[3].cache]]){
    assert(b.rechecks>a.rechecks);assert(b.reuses-a.reuses>1000);
  }
  let prior=0;
  for(const s of samples){
    // Different input or actual address randomization can reach a new PC.
    // Independently count those guest entries. Already visited PCs must cause
    // zero additional decode+emit, not simply a small estimated miss rate.
    assert.equal(s.cache.compilations-prior,s.novel);prior=s.cache.compilations;
  }
  assert(samples[2].cache.compilations>samples[1].cache.compilations+1000);
  assert(cache.compilations>samples[3].cache.compilations+1000);
  return {bindings,samples:samples.map(({run,relative,starts,novel,cache})=>({run,relative,starts,novel,cache})),refused,cache};
}
const node=verify(await lifetimeProgram({...desc,compiler,objects:[{...desc.names[0],bytes}]}));
const dir=mkdtempSync(join(tmpdir(),'physical-code-')),cc=process.env.CC||'cc',sources=fileURLToPath(new URL('./fixtures/lifetime/',import.meta.url));
try{
  const programs=[0,1].map(which=>{
    const path=join(dir,'program'+which),input='elf'+which;
    const built=spawnSync(cc,['-nostdlib','-static','-no-pie','-Wl,--build-id=none,-T,'+join(sources,'colliding.ld'),'-DSECOND='+which,join(sources,'two-functions.S'),'-o',path],{encoding:'utf8'});
    assert.ifError(built.error);assert.equal(built.status,0,built.stderr);
    const raw=readFileSync(path),child=spawnSync(path,[],{encoding:'utf8'});
    const native={status:child.status,stdout:child.stdout,stderr:child.stderr,offsets:[0,child.stdout.length,child.stderr.length]};
    assert.ifError(child.error);assert.equal(child.status,which?73:37);assert.equal(child.stderr,'');assert.equal(child.stdout,which?'bravo\n':'alpha\n');
    return {raw,native,host:path,path:'/usr/bin/study',input,digest:sha(raw)};
  });
  const swap=spawnSync('python3',[join(sources,'native-replace.py'),dir,...programs.map(p=>p.host)],{encoding:'utf8',timeout:10000});
  assert.ifError(swap.error);assert.equal(swap.status,0,swap.stderr);const nativeSwap=JSON.parse(swap.stdout);
  assert.deepEqual(nativeSwap,{blockedIn:0,existing:[37,'alpha\n',''],fresh:[73,'bravo\n','']});
  const mode=spawnSync('python3',[join(sources,'native-replace.py'),dir,...programs.map(p=>p.host),'chmod'],{encoding:'utf8',timeout:10000});
  assert.ifError(mode.error);assert.equal(mode.status,0,mode.stderr);const nativeChmod=JSON.parse(mode.stdout);
  assert.deepEqual(nativeChmod,{blockedIn:0,existing:[37,'alpha\n',''],freshErrno:13});
  const names=programs.map(({path,input,digest})=>({path,input,digest})),ident={scenario:'identities',names};
  function check(state){
    const [a,b]=programs.map(p=>p.native);assert.deepEqual(state.steps.map(s=>s.run),[a,b,b]);
    assert.equal(state.denied,13);assert.equal(state.fixedBias,22);
    const [cold,collision,warm]=state.steps.map(s=>s.cache);
    assert(collision.conflicts>cold.conflicts);assert(collision.reuses>cold.reuses);assert.equal(warm.compilations,collision.compilations);
    assert(state.pcs.includes(0x410100)&&state.pcs.includes(0x420103)); // both have the same real Wasm probe bucket
    assert.deepEqual([state.flight.compilations,state.flight.reflections,state.flight.instances,state.flight.links],[1,0,0,0]);
    assert.deepEqual([state.withdrawn.instances,state.withdrawn.links],[0,0]);
    assert(state.changed);assert.equal(state.mountErr,13);assert.match(state.refused,/mapped code changed during execution/);
    const r=state.reopen;assert.deepEqual([r.single,...r.pair,r.third,r.afterChmod],[a,a,a,a,a]);
    assert(r.chmod);assert.equal(r.chmodErr,13);assert.equal(r.stale,13);assert.match(r.recapture,/canonical inode/);
    const count=r.baseline.compilations;assert(count>1);
    assert.equal(r.together.compilations,count);assert.equal(r.together.reflections,count);
    assert.equal(r.together.instances,2*count);assert.equal(r.together.links,2*count);assert.equal(r.together.rechecks,count);
    assert.equal(r.thirdStats.compilations,count);assert.equal(r.thirdStats.reflections,count);
    assert.equal(r.thirdStats.instances,3*count);assert.equal(r.thirdStats.links,3*count);assert.equal(r.thirdStats.rechecks,2*count);
    const x=state.small;assert.deepEqual([x.one,x.again,x.held,x.competitor],[a,a,a,b]);assert(x.started);
    assert(x.cold.evictions>0&&x.cold.entries>0);assert(x.evicted.compilations>x.cold.compilations);
    for(const s of [x.cold,x.evicted,x.final])assert(s.proofBytes>0&&s.proofBytes<s.bytes&&s.bytes<=s.peakBytes&&s.peakBytes<=s.limit);
    return state;
  }
  const comparison=check(await lifetimeProgram({...ident,compiler,objects:names.map((n,i)=>({...n,bytes:programs[i].raw}))}));
  const inputs={jq:bytes,...Object.fromEntries(programs.map(p=>[p.input,p.raw]))};
  const nativeRoot=join(dir,'root');
  function artifact(path,input,compile){
    const output=join(nativeRoot,path);mkdirSync(dirname(output),{recursive:true});
    if(compile){
      const [bin,...args]=compile;
      const r=spawnSync(bin,[...args,'-o',output],{encoding:'utf8'});assert.ifError(r.error);assert.equal(r.status,0,r.stderr);
    }else writeFileSync(output,readFileSync(libcFile),{mode:0o555});
    const raw=new Uint8Array(readFileSync(output));return {path,input,bytes:raw,digest:sha(raw)};
  }
  const liveObjects=[
    artifact('/usr/bin/live-mappings','live',[musl,'-Os','-Wall','-Wextra','-Werror','-fPIE','-pie','-Wl,--build-id=none,--dynamic-linker=/lib/ld-musl-x86_64.so.1',join(sources,'mapping-client.c'),join(sources,'measure.S')]),
    artifact('/usr/lib/libc.so','libc'),
    ...['a','b'].map((suffix,i)=>artifact('/usr/lib/libwarm-'+suffix+'.so','lib'+suffix,[cc,'-shared','-nostdlib','-Wl,--build-id=none,-e,member,-soname,libwarm-'+suffix+'.so','-DVALUE='+(i?17:7),join(sources,'member.S')])),
  ];
  assert.equal(liveObjects[1].digest,'0ab9b6572f18b67e28fabafd9c6f4ec80fb873f8ba35529bae951fe72c36d2ec');
  const live={scenario:'live',names:liveObjects.map(({bytes,...n})=>n)};
  mkdirSync(join(nativeRoot,'lib'));symlinkSync('/usr/lib/libc.so',join(nativeRoot,'lib/ld-musl-x86_64.so.1'));
  const native=spawnSync('unshare',['--user','--map-root-user','--mount','--net','--propagation','private','--','chroot',nativeRoot,'/usr/bin/live-mappings'],{encoding:'utf8',env:{PATH:process.env.PATH,LC_ALL:'C'}});
  assert.ifError(native.error);assert.equal(native.status,51,native.stderr);assert.equal(native.stdout,'live:37,7,17\n');assert.equal(native.stderr,'');
  const io={status:native.status,stdout:native.stdout,stderr:native.stderr};
  function checkLive({phases,cache,...got}){
    assert.deepEqual(got,io);assert.equal(phases.length,8);
    const stable=phases[0],keys=['compilations','reflections','instances','links'];
    const report=phases.map((p,i)=>{
      const actual=keys.map(k=>p.end.observed[k]-p.begin.observed[k]);
      assert.deepEqual(actual,keys.map(k=>p.end[k]-p.begin[k]));
      if(!i)assert(actual.every(x=>x>0));
      else if([1,2,3,6,7].includes(i))assert.deepEqual(actual,[0,0,0,0]);
      else assert.deepEqual(actual,[1,1,1,1]);
      return {phase:i,pc:p.pc,grant:p.grant,generation:p.generation,physical:actual};
    });
    for(const i of [1,2,3,7])assert.deepEqual([phases[i].pc,phases[i].grant],[stable.pc,stable.grant]);
    assert.equal(stable.generation,phases[1].generation);
    assert.notEqual(phases[1].generation,phases[2].generation);assert.notEqual(phases[2].generation,phases[3].generation);
    assert.equal(phases[4].pc,phases[5].pc);assert.notEqual(phases[4].grant,phases[5].grant);assert.notEqual(phases[4].generation,phases[5].generation);
    assert.equal(phases[5].grant,phases[6].grant);assert(cache.retired>0&&cache.retained>0);
    return {io:got,phases:report,cache};
  }
  const liveNode=checkLive(await lifetimeProgram({...live,compiler,objects:liveObjects}));
  Object.assign(inputs,Object.fromEntries(liveObjects.map(o=>[o.input,o.bytes])));
  await withOriginalWorker(compiler,inputs,async(run,chromium)=>{
    const w=await run(desc);assert.ok(!w.error,w.error);const worker=verify(w.result);
    const b=await run(ident);assert.ok(!b.error,b.error);const identities=check(b.result);
    const liveW=await run(live);assert.ok(!liveW.error,liveW.error);const liveWorker=checkLive(liveW.result);
    console.log(JSON.stringify({liveNode,liveWorker,liveOriginals:live.names,compiler:sha(compiler),original:digest,chromium,linux:scenarios,node,worker,
      nativeSwap,nativeChmod,originalPrograms:names,identityLinux:programs.map(x=>x.native),identityNode:comparison,identityWorker:identities}));
  });
}finally{rmSync(dir,{recursive:true,force:true});}
