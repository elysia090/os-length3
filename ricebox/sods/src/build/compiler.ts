// Keep the resident CPU and the image-local metadata store in one offline
// distribution, but never instantiate a guest CPU merely to hold an index.
import {readFile,writeFile} from 'node:fs/promises';
const [residentPath,outputPath,directoryPath]=process.argv.slice(2);
const resident=new Uint8Array(await readFile(residentPath));
const directory=new Uint8Array(await readFile(directoryPath));
if(WebAssembly.Module.imports(new WebAssembly.Module(directory)).length)
  throw Error('catalog must have no guest or host imports');
if(WebAssembly.Module.customSections(new WebAssembly.Module(resident),'sods.engine').length)
  throw Error('resident template must not contain sods.engine');
const parts=[resident,...section('sods.engine',resident),...section('sods.directory',directory)];
const result=new Uint8Array(parts.reduce((n,b)=>n+b.length,0));
let at=0;for(const bytes of parts){result.set(bytes,at);at+=bytes.length;}
await writeFile(outputPath,result);

function uint(value: number) {
 const bytes=[];
 do {const next=value>>>7;bytes.push((value&127)|(next?128:0));value=next;} while(value);
 return bytes;
}
function section(name: string,bytes: Uint8Array) {
 const n=new TextEncoder().encode(name);
 const header=[...uint(n.length),...n];
 return [Uint8Array.from([0,...uint(header.length+bytes.length),...header]),bytes];
}
