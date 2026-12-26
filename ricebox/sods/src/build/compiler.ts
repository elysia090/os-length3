// Keep the resident CPU and the image-local metadata store in one offline
// distribution, but never instantiate a guest CPU merely to hold an index.
import {createHash} from 'node:crypto';
import {readFile,writeFile} from 'node:fs/promises';
const [residentPath,outputPath,directoryPath,mode]=process.argv.slice(2);
if (mode!==undefined && mode!=='--direct') throw Error('invalid compiler format');
const resident=new Uint8Array(await readFile(residentPath));
const directory=new Uint8Array(await readFile(directoryPath));
if(WebAssembly.Module.imports(new WebAssembly.Module(directory)).length)
  throw Error('catalog must have no guest or host imports');
if(WebAssembly.Module.customSections(new WebAssembly.Module(resident),'sods.engine').length)
  throw Error('resident template must not contain sods.engine');
// Only Image builders need a second copy of the resident as a link template.
// Direct still uses the same executable sections and private recipe directory.
const parts=[resident];
if (mode!=='--direct') parts.push(...section('sods.engine',resident));
parts.push(...section('sods.directory',directory));
// A saved machine belongs to the exact resident that laid out its memory.
parts.push(...section('sods.build',new TextEncoder().encode(createHash('sha256').update(resident).digest('hex'))));
const result=new Uint8Array(parts.reduce((n,b)=>n+b.length,0));
let at=0;for(const bytes of parts){result.set(bytes,at);at+=bytes.length;}
await writeFile(outputPath,result);

function uint(value: number) {
 const bytes=[];
 do {const next=value>>>7;bytes.push((value&127)|(next?128:0));value=next;} while(value);
 return bytes;
}
function section(name: string,bytes: Uint8Array<ArrayBuffer>) {
 const n=new TextEncoder().encode(name);
 const header=[...uint(n.length),...n];
 return [Uint8Array.from([0,...uint(header.length+bytes.length),...header]),bytes];
}
