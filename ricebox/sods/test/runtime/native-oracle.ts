// The assembler/linker and native executable are independent of the Wasm CPU.
import {execFileSync,spawnSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {open,run} from '../../src/sdk/index.ts';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
// Multiple suites can import this oracle while hooks are being registered.
// The process owns the whole fixture directory, not whichever test imported
// it first; local per-fixture subprocesses finish before test process exit.
const directory=mkdtempSync(join(tmpdir(),'sods-source-'));
process.once('exit',()=>rmSync(directory,{recursive:true,force:true}));
const compilerPath = process.env.SODS_WASM;
assert(compilerPath, 'set SODS_WASM to the official compiler');
export const translator=readFileSync(compilerPath);
export interface Fixture {file: string; elf: Buffer<ArrayBuffer>}
interface NativeInvocation { argv: string[]; env: string[] }
let serial=0;
export function assemble(text: string,script?: string): Fixture {
  const file=join(directory,String(++serial));
  writeFileSync(file+'.s',text);
  execFileSync('as',['--64','-o',file+'.o',file+'.s']);
  if(script)writeFileSync(file+'.ld',script);
  execFileSync('ld',['-m','elf_x86_64','--build-id=none',...(script?['-T',file+'.ld']:[]),'-o',file,file+'.o']);
  return {file,elf:readFileSync(file)};
}
export const halt='mov $60,%eax\n syscall';
export function guest(body: string,data='') {return '.global _start\n.text\n_start:\n'+body+'\n ud2\n'+data+'\n';}

export const translate=await open(translator);
export function startWitness(api: WebAssembly.Exports, argc: number, envc: number, size: number) {
  const run = api.run;
  assert(typeof run === 'function', 'expected the raw guest run export');
  const status: unknown = Reflect.apply(run, api, [argc,envc,size,0n,0n]);
  assert(typeof status === 'number', 'expected the raw guest exit status');
  return status;
}
export async function compare(fixture: Fixture,invocation?: NativeInvocation){
  const native=spawnSync(fixture.file,invocation?.argv.slice(1)??[],{timeout:5000,...(invocation?{argv0:invocation.argv[0],env:Object.fromEntries(invocation.env.map(s=>[s.slice(0,s.indexOf('=')),s.slice(s.indexOf('=')+1)]))}:{})});
  assert.ifError(native.error);assert.equal(native.signal,null);
  const image=translate(fixture.elf),output: [Buffer[],Buffer[]]=[[],[]];
  const status=await run(image.bytes,(fd,bytes)=>{assert(fd===1||fd===2, 'expected a native stdio descriptor');output[fd-1].push(Buffer.from(bytes));return bytes.length;},invocation);
  assert.equal(status,native.status);assert.deepEqual(Buffer.concat(output[0]),native.stdout);assert.deepEqual(Buffer.concat(output[1]),native.stderr);
  return {status,output,image};
}

/** Repeat the operation at `label` on the process's own stack until it earns
 *  a region that starts there. The operation ends in `leave`. The caller's own
 *  jump through `entry` afterwards enters that region.
 *  RBX, RBP, R12 and R14 belong to the warm-up; it restores no flags. */
export const warm=(label: string)=>`mov %rsp,%rbx; mov $5000,%ebp; lea 2f(%rip),%r14
  lea -64(%rbx),%rsp; lea -128(%rbx),%r12; jmp *entry(%rip)
  2: lea -64(%rbx),%rsp; lea -128(%rbx),%r12; dec %ebp; jnz ${label}
  lea 3f(%rip),%r14`;
export const leave='jmp *%r14; 3:';
/** Compile each region the process asks for, until it stops for good. */
export async function finish(first: number,resume: ()=>Promise<number>) {
  assert.equal(first,-2);
  let status=first;
  while(status===-2)status=await resume();
  return status;
}
/** Does this owner have a region that starts at the label? */
export function translated(api: WebAssembly.Exports,fixture: Fixture,label: string) {
  const row=execFileSync('nm',[fixture.file],{encoding:'utf8'}).split('\n').find(line=>line.endsWith(' '+label));
  assert(row,'missing symbol '+label);
  const generation=api.sods_entry_generation;
  assert(typeof generation==='function');
  return Reflect.apply(generation,api,[BigInt('0x'+row.split(' ')[0])])!==0n;
}
