// This witness passes original ELF bytes and realm-local inode grants, never
// pre-relocated memory or a JavaScript implementation of its TLS setup.
import {processImageObservation} from './process-image-observation.mjs';
import {tlsObservation} from './tls-observation.mjs';
import {openMapped} from '../../sods/userspace.mjs';
import {runStaticMappedFiles} from '../mapped-files.ts';
import {firstSpace} from '../kernel/mount.ts';
import {PidNs} from '../kernel/space.ts';
import {Cred, HOST} from '../kernel/cred.ts';
import {Vfs, mountTarget} from '../kernel/fs.ts';
import {Description, FdTable} from '../kernel/fd.ts';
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
  if (grants.length!==1 || data.staticMain!==true) throw Error('one granted static executable required');
  const [main]=grants;
  if (deny==='source') files[0].mode=0o444;
  const engine=await openMapped(compiler), pids=new PidNs(null,HOST), memories=new Set();
  let active=0, peak=0;
  async function launch({argv,env=[],stdin=[]},id) {
    const fds=new FdTable(), prefix='/process-'+id+'/';
    vfs.mkdirp(prefix);
    try {
      for (const [fd,name] of ['stdin','stdout','stderr'].entries())
        fds.install(new Description('file',{node:vfs.writeFile(prefix+name,new Uint8Array(fd ? [] : stdin)),flags:fd?1:0}),{fd});
      const observer=observeTls ? tlsObservation(objects[0].bytes) : null;
      const image=data.observeImage ? processImageObservation(objects[0].bytes) : null;
      const inspected=image ? image.observe(engine) : engine;
      const start=observer ? observer.observe(inspected) : inspected;
      const cpu=(space,options)=>{
        if(memories.has(space.memory))throw Error('independent processes shared guest writable memory');
        memories.add(space.memory);return start(space,options);
      };
      const who=data.credentials;
      const cred=who && new Cred({ns:HOST,uid:who.uid,suid:who.uid,euid:who.uid,fsuid:who.uid,gid:who.gid,sgid:who.gid,egid:who.gid,fsgid:who.gid,permitted:0n,effective:0n});
      const input={vfs,mnt,pids,fds,path,argv,env,cred};
      peak=Math.max(peak,++active);
      let status;
      try {
        status=await runStaticMappedFiles(cpu,{...input,source:main});
      } finally { --active; }
      return {...(observer ? {tls:await observer.result()} : {}),...(image?{image:await image.result()}:{}),status,stdout:[...vfs.readFile(prefix+'stdout')],stderr:[...vfs.readFile(prefix+'stderr')],
        offsets:[fds.get(1).offset,fds.get(2).offset]};
    } finally { fds.letGo(); }
  }
  if (!pair) return launch(data,1);
  const results=await Promise.all([launch(data,1),launch(pair,2)]);
  if (peak!==2 || memories.size!==2 || pids.last!==2)throw Error('two real live tasks are required');
  return {results,live:peak,backings:memories.size,pids:pids.last};
}
