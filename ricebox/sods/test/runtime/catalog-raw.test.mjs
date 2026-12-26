import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile,writeFile} from 'node:fs/promises';
import {assemble} from './support.mjs';
import {verifyCatalogRaw} from './catalog-raw-cases.mjs';
const direct=await assemble(`mov $1,%eax\nmov $1,%edi\nlea text(%rip),%rsi\nmov $3,%edx\nsyscall\nmov $60,%eax\nmov $37,%edi\nsyscall\n.data\ntext:.ascii "OK\\n"`);
const cold=await assemble(`mov $5000,%ebx\nlap:mov cell(%rip),%r11\ncall *%r11\ndec %ebx\njnz lap\nmov $1,%eax\nmov $1,%edi\nlea text(%rip),%rsi\nmov $6,%edx\nsyscall\nmov $60,%eax\nmov $37,%edi\nsyscall\nhandler:mov $1,%eax\nmov $1,%edi\nadd %eax,%edi\nmov %edi,%edx\nret\n.data\ncell:.quad handler\ntext:.ascii "READY\\n"`);
assert.equal(direct.native.status,37);assert.equal(direct.native.stdout.toString(),'OK\n');assert.equal(cold.native.status,37);assert.equal(cold.native.stdout.toString(),'READY\n');
if(process.env.CATALOG_FIXTURES){await writeFile(process.env.CATALOG_FIXTURES+'/direct',direct.bytes);await writeFile(process.env.CATALOG_FIXTURES+'/cold',cold.bytes);}
test('raw Catalog is internal; native output, real cold bind and exact owner prefixes remain public',async()=>{
 const result=await verifyCatalogRaw(await readFile(process.env.SODS_WASM),{direct:direct.bytes,cold:cold.bytes});
 console.log(JSON.stringify(result,(_,v)=>typeof v==='bigint'?v.toString():v));
});
