import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync,spawnSync} from 'node:child_process';
import {createRequire} from 'node:module';
import {readFileSync,mkdirSync,mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {tmpdir} from 'node:os';
import {assemble,guest,translator} from './native-oracle.mjs';
import {budgetGuest,largeGuest,shapeBudgetGuest} from './fragment-budget.mjs';
import {browserCheckpoint} from './cooperative-browser.mjs';
const source=resolve(dirname(fileURLToPath(import.meta.url)),'../..');
test('actual source and installed Chromium owners Stop on original burst and shape guests, then restart fresh',async t=>{
  const fixtures={};
  for(const [name,code] of Object.entries({burst:budgetGuest,shapes:shapeBudgetGuest,large:largeGuest})){
    const f=assemble(guest(code)),native=spawnSync(f.file,[],{timeout:2000});
    assert.ifError(native.error);assert.equal(native.status,37);assert.equal(native.signal,null);
    assert.equal(native.stdout.toString(),name==='large'?'':'ARM!\nDONE\n');assert.equal(native.stderr.length,0);fixtures[name]=f.elf;
  }
  t.diagnostic(JSON.stringify({route:'source',...await browserCheckpoint(join(source,'src/index.mjs'),translator,fixtures)}));
  const temp=mkdtempSync(join(tmpdir(),'ci-'));
  try{
    writeFileSync(join(temp,'package.json'),'{"private":true,"type":"module"}');
    const pkg=JSON.parse(readFileSync(join(source,'package.json')));
    execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund',join(resolve(process.env.SODS_PACKAGE_DIR),`${pkg.name}-${pkg.version}.tgz`)],{cwd:temp,env:{...process.env,npm_config_cache:join(temp,'empty')},timeout:15000,stdio:'pipe'});
    const require=createRequire(join(temp,'package.json')),entry=require.resolve('sods'),compiler=readFileSync(require.resolve('sods/compiler.wasm'));
    assert.deepEqual(compiler,translator);
    assert.deepEqual(readFileSync(entry),readFileSync(join(source,'src/index.mjs')));
    t.diagnostic(JSON.stringify({route:'installed',...await browserCheckpoint(entry,compiler,fixtures)}));
  }finally{rmSync(temp,{recursive:true,force:true});}
});
