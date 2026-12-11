// Runtime code and compiler are obtained exclusively from the npm archive.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync,spawnSync} from 'node:child_process';
import {copyFile,mkdtemp,mkdir,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {createHash,randomBytes} from 'node:crypto';
import {createRequire} from 'node:module';
const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
test('offline package supplies the same CPU to installed image, userspace and mapped main/Worker consumers',async()=>{
  const build=resolve(process.env.SODS_PACKAGE_DIR);
  const metadata=JSON.parse(await readFile(new URL('../../package.json',import.meta.url)));
  const work=await mkdtemp(join(tmpdir(),'sods-install-'));
  try {
    const fresh=join(work,'consumer');await mkdir(fresh);
    await writeFile(join(fresh,'package.json'),'{"private":true,"type":"module"}\n');
    execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund',join(build,metadata.name+'-'+metadata.version+'.tgz')],
      {cwd:fresh,timeout:15000,env:{...process.env,npm_config_cache:join(work,'empty-cache')}});
    const installed=createRequire(join(fresh,'package.json'));
    const root=resolve(dirname(installed.resolve('sods')),'..');
    for(const path of ['src/index.mjs','src/image.mjs','src/write-ticket.mjs','src/write-ticket.d.mts','src/mapped.mjs','src/mapped.d.mts','userspace.mjs','userspace.d.mts','src/engine.mjs','src/learning.mjs','src/work.mjs','src/input.mjs','src/mapped-memory.mjs'])
      assert.equal(hash(await readFile(join(root,path))),hash(await readFile(new URL('../../'+path,import.meta.url))),path);
    assert.equal(hash(await readFile(installed.resolve('sods/compiler.wasm'))),hash(await readFile(join(build,'sods.wasm'))));
    for(const name of ['installed.mjs','installed-mapped.mjs'])await copyFile(new URL(name,import.meta.url),join(fresh,name));
    const nonce=randomBytes(8).toString('hex'),file=join(work,'guest');
    await writeFile(file+'.s',`.global _start\n.text\n_start:
mov handler_cell(%rip),%r11
call *%r11
mov $60,%eax
mov $37,%edi
syscall
handler:
mov $1,%eax
mov $1,%edi
lea message(%rip),%rsi
mov $16,%edx
syscall
mov $1,%eax
mov $2,%edi
lea error(%rip),%rsi
mov $3,%edx
syscall
ret
.section .rodata
message:.ascii "${nonce}"
error:.byte 0,255,10
.balign 8
handler_cell:.quad handler\n`);
    execFileSync('as',['--64',file+'.s','-o',file+'.o']);
    execFileSync('ld',['--build-id=none','-o',file,file+'.o']);
    const native=spawnSync(file,[],{timeout:2000});assert.ifError(native.error);assert.equal(native.signal,null);
    assert.equal(native.status,37);assert.deepEqual(native.stdout,Buffer.from(nonce));assert.deepEqual(native.stderr,Buffer.from([0,255,10]));
    const expected={status:37,stdout:native.stdout.toString('hex'),stderr:native.stderr.toString('hex')};
    const result=JSON.parse(execFileSync(process.execPath,['installed.mjs',file],{cwd:fresh,encoding:'utf8',timeout:8000}));
    const wanted={image:expected,external:expected,mappedBytes:expected,mappedModule:expected};
    assert.deepEqual(result,[wanted,wanted]);
  } finally {await rm(work,{recursive:true,force:true});}
});
