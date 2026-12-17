// Real installed-package consumers; guest inputs come only from the pinned
// original index/pack verifier. No host path is a guest grant.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {execFileSync,spawnSync} from 'node:child_process';
import {createHash,randomBytes} from 'node:crypto';
import {mkdtempSync,mkdirSync,writeFileSync,readFileSync,rmSync,readdirSync,chmodSync} from 'node:fs';
import {join,resolve,dirname,relative} from 'node:path';
import {tmpdir} from 'node:os';
import {createRequire} from 'node:module';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {packageShell,checkEvents} from './package-shell.mjs';
const sha=b=>createHash('sha256').update(b).digest('hex');
const here=dirname(fileURLToPath(import.meta.url)),source=resolve(here,'../..');
const prepare=`import contextlib,importlib.util,json,pathlib,sys
spec=importlib.util.spec_from_file_location('package_profile',sys.argv[1])
p=importlib.util.module_from_spec(spec);spec.loader.exec_module(p)
with contextlib.redirect_stdout(sys.stderr): index,files=p.inputs(pathlib.Path(sys.argv[2]))
out=pathlib.Path(sys.argv[3]);out.mkdir()
for name,data in files.items(): (out/name).write_bytes(data)
print(json.dumps(p.shell_grants(index,files),separators=(',',':')))`;

test('original shells use installed Node and Chromium modules with private native oracles',async t=>{
  const build=resolve(process.env.SODS_PACKAGE_DIR),guest=resolve(process.env.SODS_GUEST);
  const compilerFile=resolve(process.env.SODS_WASM),browser=process.env.CHROMIUM||'chromium';
  const work=mkdtempSync(join(tmpdir(),'sods-shell-install-'));
  try {
    const consumer=join(work,'consumer');mkdirSync(consumer);
    writeFileSync(join(consumer,'package.json'),JSON.stringify({private:true,type:'module'}));
    const pkg=JSON.parse(readFileSync(join(source,'package.json'),'utf8'));
    execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund','--package-lock=false',join(build,`${pkg.name}-${pkg.version}.tgz`)],{
      cwd:consumer,env:{...process.env,npm_config_cache:join(work,'empty-cache')},stdio:'pipe',timeout:15000});
    const require=createRequire(join(consumer,'package.json')),entry=require.resolve('sods');
    const installed=resolve(dirname(entry),'..'),cc=require.resolve('sods/compiler.wasm');
    const compiler=readFileSync(cc);assert.deepEqual(compiler,readFileSync(compilerFile));
    const expected=['README.md','package.json','compiler.wasm','userspace.mjs','userspace.d.mts',
      'src/index.mjs','src/image.mjs','src/mapped.mjs','src/mapped.d.mts','src/write-ticket.mjs','src/write-ticket.d.mts',
      'src/engine.mjs','src/input.mjs','src/learning.mjs','src/mapped-memory.mjs','src/work.mjs'].sort();
    const inventory=[];
    function visit(dir){for(const name of readdirSync(dir,{withFileTypes:true})){
      const path=join(dir,name.name);if(name.isDirectory())visit(path);else{assert(name.isFile(),'regular package member');inventory.push(relative(installed,path));}
    }}
    visit(installed);assert.deepEqual(inventory.sort(),expected);
    for(const name of expected)if(name!=='compiler.wasm')assert.deepEqual(readFileSync(join(installed,name)),readFileSync(join(source,name)));
    const {open,run}=await import(pathToFileURL(entry).href);
    const inputs=join(work,'inputs');
    const loaded=spawnSync('python3',['-c',prepare,join(here,'../package-profile.py'),guest,inputs],{encoding:'utf8',timeout:15000});
    assert.ifError(loaded.error);assert.equal(loaded.status,0,loaded.stderr);
    const rows=JSON.parse(loaded.stdout);assert.equal(sha(JSON.stringify(rows)),'49df364dfd43755e1784ff6460f93095f25ec1f3c54d23d6911f5930f4197f23');
    for(const name of ['busybox','bash']) {
      const base=join(work,name),root=join(base,'guest');
      for(const dir of ['dev','usr','usr/bin'])mkdirSync(join(root,dir),{recursive:true});
      writeFileSync(join(root,'dev/tty'),'');
      const grants=name==='bash'?rows:[];
      for(const row of grants){const p=join(root,row.path.slice(1));
        if(row.bytes!==undefined){writeFileSync(p,Uint8Array.from(row.bytes));chmodSync(p,row.mode);}
        else if(row.size===undefined){mkdirSync(p,{recursive:true});chmodSync(p,row.mode);}
      }
      const binary=join(root,'usr/bin',name),elf=readFileSync(join(inputs,name));
      writeFileSync(binary,elf,{mode:0o755});
      const manifest=join(base,'grants.json');writeFileSync(manifest,JSON.stringify(grants));
      const files=grants.map(g=>({...g,...(g.bytes!==undefined?{bytes:Uint8Array.from(g.bytes)}:{})}));
      const image=(await open(compiler))(elf,{files}),before=image.bytes;
      assert.deepEqual(WebAssembly.Module.imports(await image.module()),[{module:'io',name:'write',kind:'function'}]);
      for(let owner=0;owner<2;owner++) {
        const nonce=randomBytes(12).toString('hex');
        // This unchanged fixture runs native private-root and source Node.
        const original=await packageShell(compiler,binary,nonce,manifest);
        const events=[];const status=await run(image,(fd,b)=>{events.push([fd,[...b]]);return b.length;},{argv:original.argv,env:[]});
        assert.equal(status,37);checkEvents(events,original.expected);assert.deepEqual(image.bytes,before);
        t.diagnostic(JSON.stringify({...original.receipt,installedNode:status,owner,entry:'sods'}));
      }
    }
    // The original driver selects installed modules for its actual Worker.
    // Its own Node comparator remains source-based; the loop above tests the
    // installed Node entry explicitly instead of relabelling that comparator.
    const checked=spawnSync('python3',[join(here,'../package-profile.py'),guest,'--runtime-drivers','--sods-wasm',cc,'--chromium',browser],{
      env:{...process.env,SODS_WASM:cc,SODS_INSTALLED_CONSUMER:consumer},encoding:'utf8',timeout:65000});
    assert.ifError(checked.error);assert.equal(checked.status,0,checked.stderr);
    const receipts=checked.stdout.trim().split('\n').filter(line=>line.startsWith('{')).map(line=>JSON.parse(line));
    assert.equal(receipts.length,2);assert.deepEqual(receipts.map(r=>r.busybox?'busybox':'bash'),['busybox','bash']);
    for(const r of receipts){assert.equal(r.chromium,37);assert.equal(r.compiler,sha(compiler));assert.equal(r.stdout,55);assert.equal(r.stderr,29);t.diagnostic(JSON.stringify({...r,installedWorker:true}));}
    // Package acceptance is not a filterable node:test arm. A missing browser
    // must remain an error even when an unrelated test filter is installed.
    const refused=spawnSync('python3',[join(here,'../package-profile.py'),guest,'--runtime-drivers','--sods-wasm',cc,'--shell','busybox','--chromium','/nonexistent'],{
      env:{...process.env,SODS_WASM:cc,SODS_INSTALLED_CONSUMER:consumer,NODE_OPTIONS:'--test-name-pattern=unrelated'},encoding:'utf8',timeout:30000});
    assert.ifError(refused.error);assert.notEqual(refused.status,0);assert.match(refused.stderr,/ENOENT/);
    t.diagnostic(JSON.stringify({inventory,compiler:sha(compiler),filterMissingBrowser:'rejected'}));
  } finally {rmSync(work,{recursive:true,force:true});}
});
