// A caller holds one physical engine while the regular TSLinux loader creates
// and retires distinct processes. All source grants and files are real.
import {liveMappings} from './lifetime-live.mjs';
import {openMapped} from '../../sods/userspace.mjs';
import {runStaticMappedFiles} from '../mapped-files.ts';
import {Vfs,MNT,mountTarget} from '../kernel/fs.ts';
import {Description,FdTable} from '../kernel/fd.ts';
import {firstSpace} from '../kernel/mount.ts';
import {HOST} from '../kernel/cred.ts';
import {captureExecutableSource} from '../kernel/executable-source.ts';
import {processImageObservation} from './process-image-observation.mjs';
const sha=async b=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',b)),x=>x.toString(16).padStart(2,'0')).join('');
// Observe actual cold binding requests; a displaced promise cannot re-enter
// without the real grant and generation check in the ordinary engine.
function trace(engine,{pcs,sharedHint,onBind,onWrite}={}) { return (space,initial)=>{
  let active=space;
  if(sharedHint){
    const grants=new WeakMap();
    active={...space,get generation(){return space.generation;},
      find(pc,generation){
        const valid=space.find(pc,generation);if(!valid)return valid;
        let hint=grants.get(valid);
        if(!hint)grants.set(valid,hint=Object.freeze({reuseHint:sharedHint,window:valid.window}));
        return hint;
      }};
  }
  function follow(stop){
    if(stop.kind==='exit')return stop;
    if(stop.kind==='need-code')return {...stop,async resume(){
      pcs?.add(Number(stop.pc));
      const promise=stop.resume();
      if(onBind){const hold=onBind(stop.pc,promise);if(hold)await hold;}
      return follow(await promise);
    }};
    if(onWrite&&stop.kind==='syscall'&&stop.number===1n)onWrite();
    return {...stop,resume(...args){return follow(stop.resume(...args));}};
  }
  return follow(engine(active,initial));
};}
export async function lifetimeProgram({compiler,objects,scenario}) {
  if(scenario==='live')return liveMappings({compiler,objects});
  const vfs=new Vfs(), mount=mountTarget(vfs),mnt=firstSpace(vfs.mount,HOST), bindings=[];
  const path='/usr/bin/study',srcdir='/usr/bin';vfs.mkdirp(srcdir);
  for(const o of objects)if(await sha(o.bytes)!==o.digest)throw Error('original ELF digest mismatch');
  function publish(o){
    const file=mount.file(path,0o555,o.bytes.length,()=>o.bytes,o.digest);
    return {file,source:captureExecutableSource(vfs,path,{origin:o.digest,size:o.bytes.length})};
  }
  let serial=0;const liveMemories=new WeakSet();
  async function launch(engine,grant,{argv=[path],stdin='',bias,observe,wrap}={}){
    const fds=new FdTable(),prefix='/run-'+(++serial)+'/';vfs.mkdirp(prefix);
    const cpu=(space,initial)=>{
      if(liveMemories.has(space.memory))throw Error('new process received an old memory');
      liveMemories.add(space.memory);bindings.push(Number(initial.entry));
      const step=wrap?wrap(engine):engine;
      return (observe?observe.observe(step):step)(space,initial);
    };
    try {
      for(const [fd,key] of ['in','out','err'].entries())fds.install(new Description('file',{node:vfs.writeFile(prefix+key,new TextEncoder().encode(fd?'':stdin)),flags:fd?1:0}),{fd});
      const status=await runStaticMappedFiles(cpu,{vfs,mnt,fds,path,source:grant.source,loadBias:bias,argv,env:['LC_ALL=C']});
      return {status,stdout:new TextDecoder().decode(vfs.readFile(prefix+'out')),stderr:new TextDecoder().decode(vfs.readFile(prefix+'err')),offsets:[0,1,2].map(fd=>fds.get(fd).offset)};
    } finally {fds.letGo();}
  }
  if(scenario==='relocate'){
    const [original]=objects, old=publish(original), engine=await openMapped(compiler), samples=[],all=new Set();
    for(const [bias,value] of [[0x400000,20],[0x400000,21],[0x800000,20],[0x800000,21]]){
      const image=processImageObservation(original.bytes),pcs=new Set();
      const run=await launch(engine,old,{bias,argv:[path,'.value + 17'],stdin:JSON.stringify({value})+'\n',observe:image,wrap:engine=>trace(engine,{pcs})});
      const meta=await image.result();
      const novel=[...pcs].filter(pc=>!all.has(pc)).length;
      for(const pc of pcs)all.add(pc);
      samples.push({bias,value,run,relative:meta.relative,starts:pcs.size,novel,cache:engine.cacheStats()});
    }
    // Replacing a pathname with the same bytes does not move its authority.
    const replacement=publish(original), before=bindings.length;
    let refused=0;try{await launch(engine,old);}catch(e){refused=e.errno;if(!refused)throw e;}
    if(bindings.length!==before)throw Error('stale original entered the CPU');
    const fresh=await launch(engine,replacement,{argv:[path,'.value + 17'],stdin:'{"value":20}\n'});
    return {samples,refused,fresh,cache:engine.cacheStats(),bindings};
  }
  if(scenario==='identities'){
    const [a,b]=objects,orig=publish(a),engine=await openMapped(compiler),hint=Object.freeze({}),steps=[];
    let replacement,replaced=0;
    const pcs=new Set();
    const inFlight=await launch(engine,orig,{wrap:eng=>trace(eng,{pcs,sharedHint:hint,onBind(){
      if(replaced++)return;
      // The old executable's real asynchronous compile started. Replace only
      // its pathname, not the inode an already running program has mapped.
      replacement=publish(b);
    }})});
    steps.push({run:inFlight,cache:engine.cacheStats()});
    let denied=0;try{await launch(engine,orig);}catch(e){denied=e.errno;if(!denied)throw e;}
    const collision=await launch(engine,replacement,{wrap:eng=>trace(eng,{sharedHint:hint})});
    steps.push({run:collision,cache:engine.cacheStats()});
    const warm=await launch(engine,replacement,{wrap:eng=>trace(eng,{sharedHint:hint})});
    steps.push({run:warm,cache:engine.cacheStats()});
    let fixedBias=0;try{await launch(engine,replacement,{bias:4096});}catch(e){fixedBias=e.errno;if(!fixedBias)throw e;}
    // Retire the actual installed executable mapping while the cold module is
    // in flight. A later normal chmod is a different Linux operation.
    let refused='',changed=false,flight;const coldEngine=await openMapped(compiler);
    try{await launch(coldEngine,replacement,{wrap:eng=>trace(eng,{sharedHint:hint,onBind(){
      if(!changed){changed=true;flight=coldEngine.cacheStats();vfs.mount.flags|=MNT.NOEXEC;}
    }})});}catch(e){refused=e.message;}
    let mountErr=0;try{await launch(coldEngine,replacement);}catch(e){mountErr=e.errno;if(!mountErr)throw e;}
    vfs.mount.flags&=~MNT.NOEXEC;
    const small=await openMapped(compiler,{cacheBytes:1500}), old=publish(a), one=await launch(small,old),
      cold=small.cacheStats(), again=await launch(small,old),evicted=small.cacheStats();
    let hasWritten=false,started=false,competitor;
    const held=await launch(small,old,{wrap:eng=>trace(eng,{onWrite(){hasWritten=true;},onBind(){
      if(hasWritten&&!started){started=true;competitor=launch(small,publish(b));return competitor;}
    }})});
    const otherRun=await competitor;
    const current=publish(a), expected={origin:a.digest,size:a.bytes.length};
    const capture=()=>({file:current.file,source:captureExecutableSource(vfs,path,expected)});
    const baseline=await openMapped(compiler),single=await launch(baseline,current);
    const twins=await openMapped(compiler),other=capture();
    if(other.source===current.source)throw Error('fresh capture reused an authorization token');
    const pair=await Promise.all([launch(twins,current),launch(twins,other)]),together=twins.cacheStats();
    const third=await launch(twins,capture()),thirdStats=twins.cacheStats();
    // Normal chmod keeps the regular inode and live mapping. A new ordinary
    // exec no longer has execute permission, even with a warm physical cache.
    let chmod=false,chmodErr=0;
    const afterChmod=await launch(twins,capture(),{wrap:eng=>trace(eng,{onBind(){
      if(!chmod){chmod=true;current.file.mode&=~0o111;}
    }})});
    try{await launch(twins,capture());}catch(e){chmodErr=e.errno;if(!chmodErr)throw e;}
    current.file.mode|=0o111;
    // A modified canonical inode cannot spend its prior origin/size to start
    // a new process or capture fresh authority. The genuine VFS changes version.
    current.file.write(0,b.bytes);
    let stale=0,recapture='';try{await launch(twins,other);}catch(e){stale=e.errno;if(!stale)throw e;}
    try{capture();}catch(e){recapture=e.message;}
    const reopen={single,baseline:baseline.cacheStats(),pair,together,third,thirdStats,afterChmod,chmod,chmodErr,stale,recapture};
    return {steps,denied,fixedBias,changed,refused,flight,mountErr,reopen,withdrawn:coldEngine.cacheStats(),pcs:[...pcs],bindings,
      small:{one,again,cold,evicted,held,started,competitor:otherRun,final:small.cacheStats()}};
  }
  throw Error('unknown lifetime workload');
}
