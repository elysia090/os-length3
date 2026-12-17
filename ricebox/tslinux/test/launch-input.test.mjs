import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import {openUserspace,startUserspace} from '../../sods/src/sdk/userspace.ts';
import {assemble,guest} from '../../sods/test/elf-fixture.mjs';
import {runFileProcess} from '../file-process.ts';
import {Description,FdTable,Vfs} from '../files.ts';
import {openFileCommands} from '../file-commands.ts';
import {compilerBytes} from './package-compiler.mjs';

const compiler=compilerBytes(process.env.SODS_USERSPACE_WASM ?? process.env.SODS_WASM);
const entropy=assemble(readFileSync(new URL('launch-entropy.S',import.meta.url),'utf8')).elf;
function output(t) {
  const vfs=new Vfs(),fd=new FdTable(),sink=vfs.writeFile('/out',new Uint8Array(0));
  t.after(()=>fd.letGo());
  fd.install(new Description('file',{node:sink,flags:1}),{fd:1});
  return {vfs,fd,read:()=>Buffer.from(vfs.readFile('/out'))};
}

test('an explicit 16-byte replay seed belongs to the launch that accepted it',async t=>{
  const {vfs,fd,read}=output(t);vfs.writeFile('/tool',entropy,0o755);
  const lentCompiler=Uint8Array.from(compiler);
  const opening=openFileCommands(lentCompiler);
  lentCompiler.fill(0xfd); // This caller may reuse its compiler input before await.
  const run=(await opening)(vfs,'/tool');
  const pool=Buffer.from(Array.from({length:18},(_,i)=>(31+17*i)&255));
  const bytes=pool.subarray(1,17), want=Buffer.from(bytes);
  const completion=run(fd,{randomBytes:bytes});
  bytes.fill(0xfd); // The next job can reuse its Buffer before promise continuations run.
  assert.equal(await completion,37);assert.deepEqual(read(),want);
});

test('a launch with no seed samples the real provider once before module preparation yields',async t=>{
  const {vfs,fd,read}=output(t);vfs.writeFile('/tool',entropy,0o755);
  const run=(await openFileCommands(compiler))(vfs,'/tool');
  const provider=globalThis.crypto,original=provider.getRandomValues;
  let delivered;let calls=0;
  t.mock.method(provider,'getRandomValues',function(view) {
    const value=Reflect.apply(original,this,[view]); // genuine host entropy
    calls++;delivered=Buffer.from(value);
    return value;
  });
  const completion=run(fd);
  assert.equal(calls,1);assert.equal(delivered.length,16);
  assert.equal(await completion,37);assert.equal(calls,1);
  assert.equal(read().equals(delivered),true,'the guest observed the bytes from that launch');
});

test('launch selects the argv and env vectors before yielding but reads their elements on entry',async t=>{
  // Ordinary argv[1] and envp[0] from a Linux initial stack with argc=2.
  const sample=assemble(guest(`
    mov 16(%rsp),%rsi; mov $1,%eax; mov $1,%edi; mov $1,%edx; syscall
    mov 32(%rsp),%rsi; mov $1,%eax; mov $1,%edi; mov $1,%edx; syscall
    mov $37,%edi; mov $60,%eax; syscall`)).elf;
  const {fd,read}=output(t),image=(await openUserspace(compiler))(sample);
  const argv=['/tool','a'],env=['b=1'],options={argv,env,randomBytes:new Uint8Array(16)};
  const completion=runFileProcess(()=>startUserspace(image,options),fd);
  options.argv=['/tool','X'];options.env=['Y=1'];
  argv[1]='C';env[0]='D=1';
  assert.equal(await completion,37);assert.equal(read().toString(),'CD');
});
