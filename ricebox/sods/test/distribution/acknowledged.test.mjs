import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync,spawnSync} from 'node:child_process';
import {copyFile,mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {createRequire} from 'node:module';

test('offline installed acknowledged stdout uses the same live real inbox in main and Worker',async t=>{
  const directory=await mkdtemp(join(tmpdir(),'sack-'));
  try {
    await writeFile(join(directory,'package.json'),'{"private":true,"type":"module"}');
    execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund',resolve(process.env.SODS_ACK_PACKAGE)],{
      cwd:directory,timeout:15000,env:{...process.env,npm_config_cache:join(directory,'empty-cache')},stdio:'pipe'
    });
    const installed=createRequire(join(directory,'package.json'));
    assert.deepEqual(await readFile(installed.resolve('sods/compiler.wasm')),await readFile(process.env.SODS_WASM));
    assert.deepEqual(await readFile(installed.resolve('sods/acknowledged-output')),await readFile(new URL('../../src/acknowledged-output.mjs',import.meta.url)));
    // A normal Linux short-write loop. Zero has its own finite no-progress
    // exit, and a later syscall explicitly computes and reads the new suffix.
    const binary=join(directory,'guest');
    await writeFile(binary+'.s',String.raw`
.global _start
.text
_start:
mov $1,%edi
lea message(%rip),%rsi
mov $14,%edx
next:
mov $1,%eax
syscall
test %rax,%rax
jle zero
add %rax,%rsi
sub %rax,%rdx
jne next
mov $37,%edi
jmp done
zero:
mov $73,%edi
done:
mov $60,%eax
syscall
.section .rodata
message:.ascii "installed ACK\n"
`);
    execFileSync('as',['--64','-o',binary+'.o',binary+'.s']);
    execFileSync('ld',['--build-id=none','-o',binary,binary+'.o']);
    const native=spawnSync(binary,[],{timeout:2000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);assert.equal(native.stderr.length,0);
    await copyFile(new URL('acknowledged.mjs',import.meta.url),join(directory,'acknowledged.mjs'));
    const result=JSON.parse(execFileSync(process.execPath,['acknowledged.mjs',binary],{cwd:directory,timeout:10000,encoding:'utf8'}));
    assert.equal(result.text,native.stdout.toString());
    assert.deepEqual(result.mainStages,result.workerStages);
    assert.deepEqual(result.mainStages,[['prepared-unsent',0],['issued-no-record',0],
      ['committed-awaiting-guest',3],['same-receipt-no-new-effect',3],['closed',14]].map(([phase,bytes])=>({phase,bytes})));
    assert.deepEqual(result.zeroStages,[{phase:'closed',bytes:0}]);
    assert.deepEqual(result.fullStages,[{phase:'closed',bytes:14}]);
    assert.equal(result.callbackRejectedBeforeOffer,true);
    assert.equal(result.status,native.status);assert.equal(result.zeroStatus,73);
    t.diagnostic(JSON.stringify(result));
  } finally {await rm(directory,{recursive:true,force:true});}
});
