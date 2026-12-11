import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Worker} from 'node:worker_threads';
import {execFileSync,spawnSync} from 'node:child_process';
import {createRequire} from 'node:module';
import {mkdtempSync,mkdirSync,readFileSync,writeFileSync,copyFileSync,rmSync} from 'node:fs';
import {dirname,join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {randomBytes,createHash} from 'node:crypto';
import {assemble,guest,translator} from './native-oracle.mjs';
import {code} from './transport-replay.mjs';
import {exercisePartial} from './transport-partial.mjs';
import {browserReplay} from './transport-browser.mjs';
const here=dirname(fileURLToPath(import.meta.url)),source=resolve(here,'../..');
const hash=b=>createHash('sha256').update(b).digest('hex');
const inputs=()=>Object.fromEntries(['old','fresh','partialOld','partialFresh'].map(key=>[key,randomBytes(8).toString('hex')]));
const expectedPartial={oldReturned:[5],oldAcceptedBytes:5,oldEvents:['offer','offer','error'],lateAccepted:false,staleWaiters:0,fresh:37,accepted:[5,11,3]};
function native(f,input){
  for(const nonce of [input.fresh,input.partialFresh]){
    const out=spawnSync(f.file,[nonce],{env:{},timeout:1500});assert.ifError(out.error);assert.equal(out.signal,null);assert.equal(out.status,37);assert.equal(out.stdout.toString(),nonce);assert.deepEqual([...out.stderr],[69,0,255]);
  }
}
test('real bounded output Stop on source and installed Node/Chromium after zero or five accepted bytes',async t=>{
  const f=assemble(guest(code)),first=inputs();native(f,first);
  assert.deepEqual(await exercisePartial(()=>new Worker(new URL('./transport-port.mjs',import.meta.url)),translator,f.elf,first.partialOld,first.partialFresh),expectedPartial);
  t.diagnostic(JSON.stringify({route:'source-node',partial:expectedPartial}));
  t.diagnostic(JSON.stringify({route:'source-chromium',...await browserReplay(join(source,'src/index.mjs'),translator,f.elf,first)}));
  const work=mkdtempSync(join(tmpdir(),'ti-'));
  try {
    writeFileSync(join(work,'package.json'),'{"private":true,"type":"module"}');
    const pkg=JSON.parse(readFileSync(join(source,'package.json'))),build=resolve(process.env.SODS_PACKAGE_DIR);
    execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund','--package-lock=false',join(build,pkg.name+'-'+pkg.version+'.tgz')],{cwd:work,env:{...process.env,npm_config_cache:join(work,'empty-cache')},timeout:15000,stdio:'pipe'});
    const require=createRequire(join(work,'package.json')),entry=require.resolve('sods'),cc=require.resolve('sods/compiler.wasm'),compiler=readFileSync(cc);
    assert.deepEqual(compiler,translator);
    const ticketUrl=execFileSync(process.execPath,['--input-type=module','--eval',"process.stdout.write(import.meta.resolve('sods/write-ticket'))"],{cwd:work,encoding:'utf8'});
    assert.equal(hash(readFileSync(entry)),hash(readFileSync(join(source,'src/index.mjs'))));
    assert.equal(hash(readFileSync(new URL(ticketUrl))),hash(readFileSync(join(source,'src/write-ticket.mjs'))));
    // The original test bodies are unchanged. These two test-only module
    // adapters resolve the real package exports, not a checkout fallback.
    mkdirSync(join(work,'src'));const tests=join(work,'engine','tests');mkdirSync(tests,{recursive:true});
    writeFileSync(join(work,'src/index.mjs'),"export {open,run} from 'sods';\n");
    writeFileSync(join(work,'src/write-ticket.mjs'),"export {writeTicket} from 'sods/write-ticket';\n");
    for(const name of ['native-oracle.mjs','transport-replay.test.mjs','transport-replay.mjs','transport-port.mjs','transport-partial.mjs'])copyFileSync(join(here,name),join(tests,name));
    const childEnv={...process.env,SODS_WASM:cc};delete childEnv.NODE_TEST_CONTEXT;
    const result=spawnSync(process.execPath,['--test','--test-reporter=tap',join(tests,'transport-replay.test.mjs')],{env:childEnv,encoding:'utf8',timeout:15000});
    assert.ifError(result.error);assert.equal(result.status,0,result.stdout+result.stderr);
    for(const summary of ['tests 3','pass 3','fail 0','skipped 0'])assert.match(result.stdout,new RegExp('^# '+summary+'$', 'm'));
    t.diagnostic(result.stdout.trim());
    const second=inputs();native(f,second);
    const {exercisePartial:installedPartial}=await import(pathToFileURL(join(tests,'transport-partial.mjs')).href);
    const partial=await installedPartial(()=>new Worker(pathToFileURL(join(tests,'transport-port.mjs'))),compiler,f.elf,second.partialOld,second.partialFresh);
    assert.deepEqual(partial,expectedPartial);t.diagnostic(JSON.stringify({route:'installed-node',partial}));
    t.diagnostic(JSON.stringify({route:'installed-chromium',...await browserReplay(entry,compiler,f.elf,second)}));
  }finally{rmSync(work,{recursive:true,force:true});}
});
