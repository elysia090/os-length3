// This witness passes original ELF bytes and realm-local inode grants, never
// pre-relocated memory or a JavaScript implementation of its TLS setup.
import {dynamicObservation} from './dynamic-observation.mjs';
import {processAbiObservation} from './process-abi-observation.mjs';
import {processImageObservation} from './process-image-observation.mjs';
import {tlsObservation} from './tls-observation.mjs';
import {openMapped} from '../../sods/userspace.mjs';
import {runMappedFiles,runStaticMappedFiles,waitMappedFiles,waitStaticMappedFiles} from '../mapped-files.ts';
import {firstSpace} from '../kernel/mount.ts';
import {PidNs} from '../kernel/space.ts';
import {Cred, HOST} from '../kernel/cred.ts';
import {Vfs, mountTarget} from '../kernel/fs.ts';
import {Description, FdTable} from '../kernel/fd.ts';
import {captureMappedLibraries} from '../kernel/mapped-libraries.ts';
import {captureExecutableSource} from '../kernel/executable-source.ts';

export async function grantProgram(data) {
  const {compiler,objects,links=[],path,deny,observeTls=false,pair}=data;
  const vfs=new Vfs(), mnt=firstSpace(vfs.mount,HOST), mount=mountTarget(vfs), files=[], grants=[];
  for (const item of objects) {
    const {path,bytes}=item, digest=Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',bytes)),
      n=>n.toString(16).padStart(2,'0')).join('');
    if (digest!==item.digest) throw Error('input digest changed: '+path);
    vfs.mkdirp(path.slice(0,path.lastIndexOf('/'))||'/');
    files.push(mount.file(path,0o555,bytes.byteLength,()=>bytes,digest));
    grants.push(captureExecutableSource(vfs,path,{origin:digest,size:bytes.byteLength}));
  }
  for (const [link,target] of links) {
    vfs.mkdirp(link.slice(0,link.lastIndexOf('/'))||'/'); vfs.symlink(target,link);
  }
  for(const path of data.directories??[])vfs.mkdirp(path);
  if(data.ownedDirectory){const home=vfs.lookup(data.ownedDirectory);home.mode=0o700;home.uid=data.credentials.uid;home.gid=data.credentials.gid;}
  for(const {path,bytes} of data.dataFiles??[])vfs.writeFile(path,new Uint8Array(bytes),0o600);
  const {staticMain=false}=data;
  if (staticMain===!!data.dynamicMain || (staticMain ? grants.length!==1 : grants.length<2)) throw Error('missing initial objects for selected profile');
  const [main,interpreter,...libs]=grants;
  let authorized=libs;
  if(!staticMain&&deny==='wrong-library') {
    const o=objects[2],other='/grant-comparison/decoy';
    const twin=mount.file(other,0o555,o.bytes.length,()=>o.bytes,o.digest);
    if(twin===files[2])throw Error('identical bytes must inhabit a different inode');
    authorized=[captureExecutableSource(vfs,other,{origin:o.digest,size:o.bytes.length}),...libs.slice(1)];
  }
  const libraries=staticMain || deny==='no-catalogue' ? undefined :
    deny==='foreign-catalogue' ? captureMappedLibraries(new Vfs(),[]) :
    captureMappedLibraries(vfs,deny==='missing-library'?libs.slice(1):authorized);
  if(!staticMain&&deny==='replace-library') {
    const o=objects[2],replacement=mount.file(o.path,0o555,o.bytes.length,()=>o.bytes,o.digest);
    if(replacement===files[2])throw Error('replacement did not change inode');
  }
  if (deny==='source') files[0].mode=0o444;
  const engine=await openMapped(compiler), pids=new PidNs(null,HOST), memories=new Set();
  let active=0, peak=0,notify;
  const waiting=data.pairAfterSyscall===undefined?null:new Promise(resolve=>{notify=resolve;});
  async function launch({argv,env=[],stdin=[]},id) {
    const fds=new FdTable(), prefix='/process-'+id+'/';
    vfs.mkdirp(prefix);
    try {
      for (const [fd,name] of ['stdin','stdout','stderr'].entries())
        fds.install(new Description('file',{node:vfs.writeFile(prefix+name,new Uint8Array(fd ? [] : stdin)),flags:fd?1:0}),{fd});
      const inherited=data.descriptorFixture?new Description('file',{node:vfs.writeFile(prefix+'inherited',Uint8Array.of(82)),flags:0}):null;
      if(inherited){fds.install(inherited,{fd:12,cloexec:true});fds.install(inherited,{fd:13});}
      const observer=observeTls ? tlsObservation(objects[0].bytes) : null;
      const image=data.observeImage ? processImageObservation(objects[0].bytes) : null;
      const inspected=image ? image.observe(engine) : engine;
      const dynamic=data.observeGrants ? dynamicObservation(objects,files,deny) : null;
      const start=observer ? observer.observe(inspected) : dynamic ? dynamic.observe(inspected) : inspected;
      const abi=data.observeAbi||waiting?processAbiObservation(nr=>{
        if(id!==1||nr!==data.pairAfterSyscall)return;
        if(data.pairAfterFile){try{if(vfs.readFile(data.pairAfterFile).length!==4)return;}catch(cause){if(cause.errno===2)return;throw cause;}}
        notify();
      }):null;
      const run=abi?abi.observe(start):start;
      const cpu=(space,options)=>{
        if(memories.has(space.memory))throw Error('independent processes shared guest writable memory');
        memories.add(space.memory);return run(space,options);
      };
      const who=data.credentials;
      const cred=who && new Cred({ns:HOST,uid:who.uid,suid:who.uid,euid:who.uid,fsuid:who.uid,gid:who.gid,sgid:who.gid,egid:who.gid,fsgid:who.gid,permitted:0n,effective:0n});
      const input={vfs,mnt,pids,fds,path,argv,env,cred};
      peak=Math.max(peak,++active);
      let status,failure;
      try {
        if (staticMain) status=await (data.rawWait?waitStaticMappedFiles:runStaticMappedFiles)(cpu,{...input,source:main});
        else {
          const selection={main,interpreter:deny==='wrong-interpreter'?main:interpreter,libraries,
            // Even an unavailable prepared selection must not elect demand compilation.
            ...(deny==='prepared-code'?{preparedCode:null}:{})};
          let reads=0;
          try {status=await (data.rawWait?waitMappedFiles:runMappedFiles)(cpu,{...input,get sources(){++reads;return selection;}});}
          finally {if(reads!==1)throw Error('launch did not snapshot exactly one source selection');}
        }
      } catch(cause) {
        if(!dynamic)throw cause;
        failure={name:cause.name,message:cause.message,...(cause.errno!==undefined?{errno:cause.errno}:{})};
      } finally { --active; }
      return {...(data.observeAbi?{calls:abi.calls,stdinOffset:fds.get(0).offset}:{}),
        ...(inherited?{inheritedOffset:inherited.offset,parentSlots:[fds.get(12)===inherited,fds.get(13)===inherited]}:{}),...(observer ? {tls:await observer.result()} : {}),...(image?{image:await image.result()}:{}),...(dynamic?{grants:dynamic.audit}:{}),...(failure?{failure}:{status}),stdout:[...vfs.readFile(prefix+'stdout')],stderr:[...vfs.readFile(prefix+'stderr')],
        offsets:[fds.get(1).offset,fds.get(2).offset]};
    } finally { fds.letGo(); }
  }
  if (!pair) return launch(data,1);
  const first=launch(data,1);
  if(waiting)await Promise.race([waiting,first.then(()=>{throw Error('receiver terminated before the requested OS wait');})]);
  const results=await Promise.all([first,launch(pair,2)]);
  if (peak!==2 || memories.size!==2 || pids.last!==2)throw Error('two real live tasks are required');
  const launched={results,live:peak,backings:memories.size,pids:pids.last};
  if(data.afterPair){
    const after=await launch(data.afterPair,3);
    return {...launched,after,totalBackings:memories.size,lastPid:pids.last};
  }
  return launched;
}
