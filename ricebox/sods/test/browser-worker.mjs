// The browser's real dedicated module Worker. Only the public two-function API.
import {open,run} from '../src/index.mjs';
const sha=async bytes=>Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',bytes)),b=>b.toString(16).padStart(2,'0')).join('');
if(typeof DedicatedWorkerGlobalScope!=='undefined' && self instanceof DedicatedWorkerGlobalScope){
  self.onmessage=async ({data:{name,argv}})=>{
    let stage='fetch';
    try{
      const load=async path=>{const r=await fetch(path);if(!r.ok)throw Error('asset '+r.status);return new Uint8Array(await r.arrayBuffer())};
      const [compiler,elf]=await Promise.all([load('/translator.wasm'),load('/elf/'+name)]);
      self.postMessage({kind:'identity',dedicated:true,compiler:await sha(compiler),elf:await sha(elf)});
      stage='open';const translate=await open(compiler);
      stage='translate'; const program=translate(elf);
      self.postMessage({kind:'imports',imports:WebAssembly.Module.imports(await program.module())});
      stage='run';const status=await run(program,(fd,bytes)=>{
        self.postMessage({kind:'write',fd,bytes:Array.from(bytes)});
        return bytes.length;
      },argv?{argv,env:[]}:{});
      self.postMessage({kind:'exit',status,work:program.work});
    }catch(e){self.postMessage({kind:'rejected',stage,error:e.name})}
  };
}
