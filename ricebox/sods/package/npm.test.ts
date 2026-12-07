import assert from 'node:assert/strict';
import {test} from 'node:test';
import {mkdtempSync, readFileSync, readdirSync, existsSync, rmSync, mkdirSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, dirname, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {execFileSync} from 'node:child_process';
const builder = fileURLToPath(new URL('npm.ts', import.meta.url));
function files(dir: string): string[] {
  return readdirSync(dir,{withFileTypes:true}).flatMap(e=>e.isDirectory()?files(join(dir,e.name)):[join(dir,e.name)]);
}
function unpack(work: string): string {
  const out=join(work,'built');
  execFileSync(process.execPath,[builder,out],{stdio:'pipe',timeout:30_000});
  const packed=JSON.parse(execFileSync('npm',['pack','--ignore-scripts','--offline','--json','--pack-destination',work],
    {cwd:out,env:{...process.env,npm_config_cache:join(work,'cache')},encoding:'utf8',timeout:30_000}));
  const consumer=join(work,'consumer'),pkg=join(consumer,'node_modules/sods');mkdirSync(pkg,{recursive:true});
  execFileSync('tar',['-xf',join(work,packed[0].filename),'--strip-components=1','-C',pkg]);
  return consumer;
}
test('standalone tarball exposes only translator, host, and target modules',()=>{
  const work=mkdtempSync(join(tmpdir(),'sods-package-'));
  try {
    const consumer=unpack(work),pkg=join(consumer,'node_modules/sods');
    const manifest=JSON.parse(readFileSync(join(pkg,'package.json'),'utf8'));
    assert.equal(manifest.private,true);assert.equal(manifest.dependencies,undefined);
    assert.deepEqual(Object.keys(manifest.exports),['./translate','./host','./targets']);
    assert.ok(!existsSync(join(pkg,'runtime/linux.js')));
    assert.ok(!existsSync(join(pkg,'runtime/linux')));
    assert.equal(existsSync(join(pkg,'runtime/core')),false);
    for(const path of files(pkg).filter(p=>/\.(ts|js)$/.test(p))) {
      const source=readFileSync(path,'utf8');
      for(const m of source.matchAll(/['"](\.[^'"\n]+\.(?:ts|js))['"]/g)) assert.ok(existsSync(resolve(dirname(path),m[1])),`${path}: ${m[1]}`);
    }
    writeFileSync(join(consumer,'check.mjs'),`
      for(const name of ['translate','host','targets']) await import('sods/'+name);
      console.log('ok');
    `);
    assert.match(execFileSync(process.execPath,['--no-experimental-strip-types','check.mjs'],{cwd:consumer,encoding:'utf8',timeout:30_000}),/ok/);
    assert.throws(()=>execFileSync(process.execPath,[builder,join(work,'built')],{stdio:'pipe'}),/Refusing to replace/);
  } finally {rmSync(work,{recursive:true,force:true});}
});
