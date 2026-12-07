import assert from 'node:assert/strict';
import {test} from 'node:test';
import {mkdtempSync, readFileSync, rmSync, mkdirSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {execFileSync} from 'node:child_process';
const builder = fileURLToPath(new URL('../../distribution/build/npm.ts', import.meta.url));
function unpack(work: string): string {
  const out=join(work,'built');
  execFileSync(process.execPath,[builder,out,'--runtime-only'],{stdio:'pipe',timeout:30_000});
  const packed=JSON.parse(execFileSync('npm',['pack','--ignore-scripts','--offline','--json','--pack-destination',work],
    {cwd:out,env:{...process.env,npm_config_cache:join(work,'cache')},encoding:'utf8',timeout:30_000}));
  const consumer=join(work,'consumer'),pkg=join(consumer,'node_modules/ricebox');mkdirSync(pkg,{recursive:true});
  execFileSync('tar',['-xf',join(work,packed[0].filename),'--strip-components=1','-C',pkg]);
  return consumer;
}
const selectedTranslator=process.env.SODS_TRANSLATOR_WASM;
// The installed consumer has a different cwd from the fixture's caller.
const translator=selectedTranslator && resolve(selectedTranslator);
test('installed package runs real ELF inline and in Node CPU Worker with ordinary Vfs storage',{skip:!translator},()=>{
  const work=mkdtempSync(join(tmpdir(),'tslinux-execution-'));
  try {
    const consumer=unpack(work);
    writeFileSync(join(work,'exit.s'),'.global _start\n.text\n_start:\n mov $2,%rax\n lea path(%rip),%rdi\n mov $66,%rsi\n mov $420,%rdx\n syscall\n mov %rax,%r12\n mov %rax,%rdi\n mov $1,%rax\n lea message(%rip),%rsi\n mov $3,%rdx\n syscall\n mov $3,%rax\n mov %r12,%rdi\n syscall\n mov $60,%rax\n mov $42,%rdi\n syscall\n.section .rodata\npath: .asciz "/created"\nmessage: .ascii "new"\n');
    execFileSync('cc',['-nostdlib','-static','-Wl,--build-id=none',join(work,'exit.s'),'-o',join(work,'exit')]);
    writeFileSync(join(work,'zero.s'),readFileSync(join(work,'exit.s'),'utf8').replace('mov $42,%rdi','mov $0,%rdi'));
    execFileSync('cc',['-nostdlib','-static','-Wl,--build-id=none',join(work,'zero.s'),'-o',join(work,'zero')]);
    writeFileSync(join(consumer,'run.mjs'),`
      import assert from 'node:assert/strict'; import {readFileSync,writeFileSync} from 'node:fs';
      import {linux,RemoteKernel,Vfs,loadTranslator} from 'ricebox/tslinux';
      for(const inline of [true,false]) for(const code of [0,42]) {
        const vfs=new Vfs();
        vfs.writeFile('/bin/exit',readFileSync(code ? ${JSON.stringify(join(work,'exit'))} : ${JSON.stringify(join(work,'zero'))}),0o755);
        const translate=await loadTranslator(readFileSync(${JSON.stringify(translator)}));
        const k=linux({vfs,translate,inline,passOn:false,console:{write(){},read:()=>null}});
        assert.equal(k instanceof RemoteKernel,!inline);
        const adopted=[];
        if(k instanceof RemoteKernel) {
          const adopt=k.adoptWorker.bind(k);
          k.adoptWorker=hand=>{adopted.push(hand);return adopt(hand);}; // Observe actual host adoption, without changing ownership.
        }
        // spawn drives the selected scheduler, including the RemoteKernel door.
        // Failure destroys this test's child realm.
        assert.equal(await k.spawn('/bin/exit',['/bin/exit'],[],'/'),code << 8);
        assert.equal(new TextDecoder().decode(vfs.file('/created').bytes()),'new');
        const result=new Uint8Array(vfs.file('/created').bytes());
        writeFileSync('result.bin',result);
        assert.deepEqual(readFileSync('result.bin'),Buffer.from('new'));
        assert.equal(k.tasks.size,0); assert.equal(k.runq.length,0); assert.equal(k.blocked.size,0);
        assert.equal(k.current,null); assert.equal(k.failedPreparations?.size ?? 0,0);
        if(k instanceof RemoteKernel) {
          k.close(); // synchronous request, not by itself a stop barrier
          const evidence=await k.snapshotWorkerStops();
          assert.ok(adopted.length>0); // Real Node execution, independent of remaining snapshot size.
          const allStops=await Promise.all(adopted.map(hand=>hand.stop.evidence()));
          assert.ok(allStops.every(result=>result.stopped && !('requestFailure' in result) && !('notificationFailure' in result)));
          assert.equal(evidence.unconfirmed,0);
          assert.equal(evidence.observedStopped,evidence.captured); assert.deepEqual(evidence.failures,[]);
        }
        assert.deepEqual(result,new TextEncoder().encode('new'));
      }
      console.log('execution-ok');
    `);
    const env={...process.env};delete env.SODS_INLINE;
    assert.match(execFileSync(process.execPath,['--no-experimental-strip-types','run.mjs'],{cwd:consumer,env,encoding:'utf8',timeout:30_000}),/execution-ok/);
  } finally {rmSync(work,{recursive:true,force:true});}
});
