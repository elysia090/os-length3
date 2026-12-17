// This witness only supplies browser I/O. All index checks, code preparation,
// inode permissions, execution and fd writes belong to the real implementations.
import {prepareStagedFile} from '../../../runtime/packed-file.ts';
import {File,FdTable,Description} from '../../../../tslinux/files.ts';
const get=async path=>{
  const r=await fetch('/release/'+path);
  if(r.status!==200)throw Error('unavailable asset');
  return new Uint8Array(await r.arrayBuffer());
};
onmessage=async({data:{pin,program,sourcePin,argument}})=>{
  const fd=new FdTable();
  try {
    const about=JSON.parse(new TextDecoder().decode(await get('webroot.json')));
    if(about.index.sha256!==pin)throw Error('wrong trusted index');
    const out=new File(),err=new File();
    fd.install(new Description('file',{node:out,flags:1}),{fd:1});
    fd.install(new Description('file',{node:err,flags:1}),{fd:2});
    const run=await prepareStagedFile({about,index:{bytes:await get(about.index.path),sha256:pin},program,
      sourceSha256:sourcePin,read:a=>get(a.path),range:async(name,at,len)=>{
        const r=await fetch('/release/packs/'+name,{headers:{Range:'bytes='+at+'-'+(at+len-1)}});
        if(r.status!==206)throw Error('expected exact pack range');return new Uint8Array(await r.arrayBuffer());
      }});
    const argv=[program,argument], status=[await run(fd,{argv}),await run(fd,{argv})];
    postMessage({status,out:[...out.bytes()],err:[...err.bytes()],offset:[fd.get(1).offset,fd.get(2).offset]});
  } catch(e){postMessage({failure:String(e.stack||e)})}
  finally {fd.letGo();}
};
