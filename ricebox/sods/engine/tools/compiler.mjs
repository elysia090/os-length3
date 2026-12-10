// Keep the resident CPU and the image-local metadata store in one offline
// distribution, but never instantiate a guest CPU merely to hold an index.
import {readFile,writeFile} from 'node:fs/promises';
const [source,destination,catalogPath]=process.argv.slice(2);
const raw=new Uint8Array(await readFile(source));
const catalog=new Uint8Array(await readFile(catalogPath));
if(WebAssembly.Module.imports(new WebAssembly.Module(catalog)).length)
  throw Error('catalog must have no guest or host imports');
if(WebAssembly.Module.customSections(new WebAssembly.Module(raw),'sods.engine').length)
  throw Error('resident template must not contain sods.engine');
function uint(value) {
 const bytes=[];
 do {const next=value>>>7;bytes.push((value&127)|(next?128:0));value=next;} while(value);
 return bytes;
}
function section(name,bytes) {
 const n=new TextEncoder().encode(name);
 const header=[...uint(n.length),...n];
 return [Uint8Array.from([0,...uint(header.length+bytes.length),...header]),bytes];
}
const parts=[raw,...section('sods.engine',raw),...section('sods.directory',catalog)];
const result=new Uint8Array(parts.reduce((n,b)=>n+b.length,0));
let at=0;for(const bytes of parts){result.set(bytes,at);at+=bytes.length;}
await writeFile(destination,result);
