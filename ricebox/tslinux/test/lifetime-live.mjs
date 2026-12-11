import {countPhysical} from './lifetime-counts.mjs';
import {openMapped} from '../../sods/userspace.mjs';
import {runMappedFiles} from '../mapped-files.ts';
import {Vfs,mountTarget} from '../kernel/fs.ts';
import {Description,FdTable} from '../kernel/fd.ts';
import {firstSpace} from '../kernel/mount.ts';
import {HOST} from '../kernel/cred.ts';
import {captureExecutableSource} from '../kernel/executable-source.ts';
import {captureMappedLibraries} from '../kernel/mapped-libraries.ts';
export const liveMappings=data=>countPhysical(sample=>runLive(data,sample));
async function runLive({compiler,objects},sample) {
  const vfs=new Vfs(),mount=mountTarget(vfs),mnt=firstSpace(vfs.mount,HOST),fds=new FdTable();
  const grants=[];
  for(const {path,bytes,digest} of objects){
    const hash=Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',bytes)),x=>x.toString(16).padStart(2,'0')).join('');
    if(hash!==digest)throw Error('original mapping input changed');
    vfs.mkdirp(path.slice(0,path.lastIndexOf('/')));
    mount.file(path,0o555,bytes.length,()=>bytes,digest);
    grants.push(captureExecutableSource(vfs,path,{origin:digest,size:bytes.length}));
  }
  vfs.mkdirp('/lib');vfs.symlink('/usr/lib/libc.so','/lib/ld-musl-x86_64.so.1');
  const path=objects[0].path,engine=await openMapped(compiler), phases=[], seen=new WeakMap();let identities=0;
  const id=x=>{if(!seen.has(x))seen.set(x,++identities);return seen.get(x);};
  const cpu=(space,initial)=>{
    function follow(s){
      if(s.kind==='exit')return s;
      if(s.kind==='syscall' && s.number===39n && s.args[0]===0x534f4453n){
        const [_,phase,edge,pc]=s.args,grant=space.find(pc,space.generation);
        if(!grant)throw Error('marker does not point to an actual live executable');
        const n=Number(phase),row=(phases[n]??={phase:n,pc:Number(pc),grant:id(grant),generation:id(space.generation)});
        if(row.pc!==Number(pc)||row.grant!==id(grant)||row.generation!==id(space.generation))throw Error('measurement crossed a mapping change');
        row[edge?'end':'begin']={...engine.cacheStats(),observed:sample()};
      }
      return {...s,resume(...args){const next=s.resume(...args);return next?.then?next.then(follow):follow(next);}};
    }
    return follow(engine(space,initial));
  };
  const [main,interpreter,...libraries]=grants;
  try{
    for(const [fd,key]of ['in','out','err'].entries())fds.install(new Description('file',{node:vfs.writeFile('/'+key,new Uint8Array()),flags:fd?1:0}),{fd});
    const status=await runMappedFiles(cpu,{vfs,mnt,fds,path,argv:[path],env:['LC_ALL=C'],sources:{main,interpreter,libraries:captureMappedLibraries(vfs,libraries)}});
    return {status,stdout:new TextDecoder().decode(vfs.readFile('/out')),stderr:new TextDecoder().decode(vfs.readFile('/err')),phases,cache:engine.cacheStats()};
  }finally{fds.letGo();}
}
