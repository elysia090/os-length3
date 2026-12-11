// The assembler/linker and native executable are independent of the Wasm CPU.
import {execFileSync,spawnSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {open,run} from '../../src/index.mjs';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after} from 'node:test';
const directory=mkdtempSync(join(tmpdir(),'sods-source-'));
after(()=>rmSync(directory,{recursive:true,force:true}));
export const translator=readFileSync(process.env.SODS_WASM);
let serial=0;
export function assemble(text,script) {
  const file=join(directory,String(++serial));
  writeFileSync(file+'.s',text);
  execFileSync('as',['--64','-o',file+'.o',file+'.s']);
  if(script)writeFileSync(file+'.ld',script);
  execFileSync('ld',['-m','elf_x86_64','--build-id=none',...(script?['-T',file+'.ld']:[]),'-o',file,file+'.o']);
  return {file,elf:readFileSync(file)};
}
export const halt='mov $60,%eax\n syscall';
export function guest(body,data='') {return '.global _start\n.text\n_start:\n'+body+'\n ud2\n'+data+'\n';}

export const translate=await open(translator);
export const startWitness=(api,argc,envc,size)=>api.run(argc,envc,size,0n,0n);
export async function compare(fixture,invocation){
  const native=spawnSync(fixture.file,invocation?.argv.slice(1)??[],{timeout:5000,...(invocation?{argv0:invocation.argv[0],env:Object.fromEntries(invocation.env.map(s=>[s.slice(0,s.indexOf('=')),s.slice(s.indexOf('=')+1)]))}:{})});
  assert.ifError(native.error);assert.equal(native.signal,null);
  const image=translate(fixture.elf),output=[[],[]];
  const status=await run(image.bytes,(fd,bytes)=>{output[fd-1].push(Buffer.from(bytes));return bytes.length;},invocation);
  assert.equal(status,native.status);assert.deepEqual(Buffer.concat(output[0]),native.stdout);assert.deepEqual(Buffer.concat(output[1]),native.stderr);
  return {status,output,image};
}
