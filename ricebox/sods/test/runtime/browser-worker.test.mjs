// Run on Linux/x86-64: SODS_WASM=/.../sods.wasm CHROMIUM=/path/to/chromium
// timeout --kill-after=2s 28s node --test test/browser-worker.test.mjs ; no external network.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {createServer} from 'node:http';
import {createHash} from 'node:crypto';
import {spawn,execFileSync,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {readFileSync,writeFileSync,mkdtempSync,mkdirSync,readdirSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {createRequire} from 'node:module';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {code as transportCode} from './transport-replay.mjs';
import {randomBytes} from 'node:crypto';
import {budgetGuest,largeGuest,shapeBudgetGuest,distinctBudgetGuest,distinctBlockCount,distinctExpected} from './fragment-budget.mjs';
import {packageShell,checkEvents} from './package-shell.mjs';
const sha=v=>createHash('sha256').update(v).digest('hex');
const local=f=>readFileSync(new URL(f,import.meta.url));
const halt='movabs $0x10000003c,%rax\n syscall';
// Touch all 16 process-entry entropy bytes inside the ELF, but never send
// those bytes to the host, page, watchdog or test log.
const requireRandom=`mov (%rsp),%r8; lea 16(%rsp,%r8,8),%r8
  .Lenv: mov (%r8),%rax; add $8,%r8; test %rax,%rax; jne .Lenv
  .Laux: mov (%r8),%rcx; mov 8(%r8),%rax; add $16,%r8
  test %rcx,%rcx; je bad; cmp $25,%rcx; jne .Laux
  mov (%rax),%r10; mov 8(%rax),%r11\n`;
const stdio='lea out(%rip),%rsi\n mov $3,%edx\n movabs $0x100000001,%rdi\n movabs $0x100000001,%rax\n syscall\n cmp $3,%rax\n jne bad\n lea err(%rip),%rsi\n mov $2,%edx\n mov $2,%edi\n mov $1,%eax\n syscall\n cmp $2,%rax\n jne bad\n lea again(%rip),%rsi\n mov $1,%edx\n mov $1,%edi\n mov $1,%eax\n syscall\n cmp $1,%rax\n jne bad\n mov $37,%edi\n jmp done\n bad: mov $99,%edi\n done: '+halt+'\n ud2\n.section .rodata\nout: .byte 79,0,75\nerr: .byte 69,255\nagain: .byte 10';
// An actual runtime-only callee must return before the three independent writes.
const checkedCall='mov $5,%r15d; lea late(%rip),%rbp; call *%rbp; cmp $37,%r15d; jne bad;\n';
const late='\n.text\nlate: add $32,%r15d; ret';
const spin='lea tick(%rip),%rsi\n mov $1,%edx\n mov $2,%edi\n mov $1,%eax\n syscall\n loop: jmp loop\n.section .rodata\ntick: .byte 84';
const expected=[[1,[79,0,75]],[2,[69,255]],[1,[10]]];
const onlyWrite=[{module:'io',name:'write',kind:'function'}];
const armMs=180;
async function witness(file,nonce,manifest) {
  assert.equal(process.platform,'linux');assert.equal(process.arch,'x64');
  const browser=process.env.CHROMIUM||'chromium';
  const built=readFileSync(process.env.SODS_WASM);
  // For the installation gate, both Node and Chromium receive code from the
  // separately installed tarball, never from the checkout as a fallback.
  const consumer=process.env.SODS_INSTALLED_CONSUMER;
  const installed=consumer && createRequire(join(resolve(consumer),'package.json'));
  const entry=installed ? installed.resolve('sods') : fileURLToPath(new URL('../../src/index.mjs',import.meta.url));
  const compiler=installed ? readFileSync(installed.resolve('sods/compiler.wasm')) : built;
  assert.equal(sha(compiler),sha(built),'packaged compiler differs from the tested build');
  const {open,run}=await import(pathToFileURL(entry).href);
  const sources=readdirSync(dirname(entry)).filter(name=>name.endsWith('.mjs')).map(name=>
    ['/src/'+name,['text/javascript',readFileSync(join(dirname(entry),name))]]);
  const scratch=mkdtempSync(join(tmpdir(),'sods-browser-')),profile=join(scratch,'profile');
  const env={...process.env,HOME:join(scratch,'home'),TMPDIR:join(scratch,'tmp'),XDG_CONFIG_HOME:join(scratch,'config'),XDG_CACHE_HOME:join(scratch,'cache'),XDG_RUNTIME_DIR:join(scratch,'runtime'),DBUS_SESSION_BUS_ADDRESS:'unix:path=/nonexistent',GTK_USE_PORTAL:'0'};
  for(const k of ['HOME','TMPDIR','XDG_CONFIG_HOME','XDG_CACHE_HOME','XDG_RUNTIME_DIR'])mkdirSync(env[k],{mode:0o700});
  delete env.DISPLAY;delete env.WAYLAND_DISPLAY;delete env.CHROME_USER_DATA_DIR;
  function assemble(name,code){
    const f=join(scratch,name);writeFileSync(f+'.s','.global _start\n.text\n_start:\n '+code+'\n');
    execFileSync('as',['--64','-o',f+'.o',f+'.s'],{env});
    execFileSync('ld',['-m','elf_x86_64','--build-id=none','-o',f,f+'.o'],{env});
    return readFileSync(f);
  }
  let child,server,deadline;let stderr='';
  try{
    const pkg=file ? await packageShell(compiler,file,nonce,manifest) : null;
    let bin,native,nativeRead,nodeStatus,replayRecipe=null;const writes=[];
    if(pkg)bin={[pkg.name]:pkg.elf};
    else {
      bin={stdio:assemble('stdio',requireRandom+checkedCall+stdio+late),illegal:assemble('illegal','ud2\n mov $78,%edi\n '+halt+'\n ud2'),noread:assemble('noread','xor %eax,%eax\n xor %edi,%edi\n xor %esi,%esi\n xor %edx,%edx\n syscall\n mov $73,%edi\n '+halt+'\n ud2'),spin:assemble('spin',spin)};
      for(const [name,program] of [['burst',budgetGuest],['shapes',shapeBudgetGuest],['large',largeGuest]]) {
        bin[name]=assemble(name,program);
        const out=spawnSync(join(scratch,name),[],{env:{},timeout:2000});
        assert.ifError(out.error);assert.equal(out.status,37);assert.equal(out.stderr.length,0);
        assert.equal(out.stdout.toString(),name!=='large'?'ARM!\nDONE\n':'');
      }
      bin.distinct=assemble('distinct',distinctBudgetGuest);
      const nativeDistinct=spawnSync(join(scratch,'distinct'),[],{env:{},timeout:2000});
      assert.ifError(nativeDistinct.error);assert.equal(nativeDistinct.signal,null);
      assert.equal(nativeDistinct.status,37);assert.equal(nativeDistinct.stderr.length,0);
      assert.deepEqual([...nativeDistinct.stdout],distinctExpected);
      bin.transport=assemble('transport',transportCode);
      replayRecipe={old:randomBytes(8).toString('hex'),fresh:randomBytes(8).toString('hex')};
      const n=spawnSync(join(scratch,'transport'),[replayRecipe.fresh],{env:{},timeout:2000});assert.ifError(n.error);
      assert.equal(n.status,37);assert.equal(n.stdout.toString(),replayRecipe.fresh);assert.deepEqual([...n.stderr],[69,0,255]);
      bin.header=bin.stdio.subarray(0,63);
      nativeRead=spawnSync(join(scratch,'noread'),[],{timeout:1500});
      assert.ifError(nativeRead.error);assert.equal(nativeRead.signal,null);assert.equal(nativeRead.status,73);
      native=spawnSync(join(scratch,'stdio'),[],{timeout:1500});
      assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
      assert.deepEqual([...native.stdout],[79,0,75,10]);assert.deepEqual([...native.stderr],[69,255]);
      const translate=await open(compiler);nodeStatus=await run(translate(bin.stdio),(fd,b)=>{writes.push([fd,[...b]]);return b.length});
      assert.equal(nodeStatus,37);assert.deepEqual(writes,expected);
      for(const k of ['illegal','noread'])await assert.rejects(run(translate(bin[k]).bytes,()=>assert.fail('unexpected output')),WebAssembly.RuntimeError);
      assert.throws(()=>translate(bin.header),RangeError);
    }
    const cases=pkg ? [{name:pkg.name,argv:pkg.argv,rows:pkg.rows,timeoutMs:12000}]
      : ['stdio','illegal','noread','header','spin','stdio'].map(name=>({name}));
    const assets=new Map([
      ['/',['text/html',"<!doctype html><meta charset=utf-8><script type=module src='/test/browser-page.mjs'></script>"]],
      ['/cases.json',['application/json',JSON.stringify(cases)]],
      ['/test/browser-page.mjs',['text/javascript',local('../browser-page.mjs')]],
      ['/test/browser-worker.mjs',['text/javascript',local('browser-worker.mjs')]],
      ['/transport.json',['application/json',JSON.stringify(replayRecipe)]],
      ...['transport-port.mjs','transport-replay.mjs','fragment-budget.mjs'].map(n=>['/test/'+n,['text/javascript',local(n)]]),
      ...sources,
      ['/translator.wasm',['application/wasm',compiler]],
      ...Object.entries(bin).map(([name,b])=>['/elf/'+name,['application/octet-stream',b]])
    ]);
    let resolve,reject,armed=0;const result=new Promise((yes,no)=>{resolve=yes;reject=no});
    server=createServer(async(req,res)=>{
      try{
        if(req.headers.host!=='127.0.0.1:'+server.address().port){res.writeHead(400).end();return}
        if(req.method==='GET'&&assets.has(req.url)){
          const [type,v]=assets.get(req.url);res.writeHead(200,{'content-type':type,...(!pkg?{'cross-origin-opener-policy':'same-origin','cross-origin-embedder-policy':'require-corp'}:{}),'cache-control':'no-store','content-security-policy':"default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'"}).end(v);return;
        }
        if(req.method==='POST'&&(req.url==='/watchdog'||req.url==='/result')){
          const chunks=[];for await(const b of req)chunks.push(b);const data=JSON.parse(Buffer.concat(chunks));
          if(req.url==='/watchdog'){
            assert.deepEqual(data,{name:'spin',index:4,fd:2,bytes:[84]});assert.equal(++armed,1);
            setTimeout(()=>res.end('terminate'),armMs);return;
          }
          res.end('ok');resolve(data);return;
        }
        res.writeHead(404).end();
      }catch(e){res.writeHead(400).end();reject(e)}
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const version=execFileSync(browser,['--version'],{env,encoding:'utf8'}).trim();
    child=spawn(browser,['--headless','--no-first-run','--no-default-browser-check','--noerrdialogs','--disable-dev-shm-usage','--disable-gpu','--disable-sync','--disable-background-networking','--disable-component-update','--disable-breakpad','--disable-crash-reporter','--password-store=basic','--user-data-dir='+profile,'http://127.0.0.1:'+server.address().port+'/'],{env,detached:true,stdio:['ignore','ignore','pipe']});
    child.stderr.on('data',b=>{stderr=(stderr+b).slice(-4500)});
    child.on('error',reject);child.on('exit',(code,signal)=>reject(Error('early Chromium exit: '+code+'/'+signal+' '+stderr)));
    deadline=setTimeout(()=>reject(Error('outer browser deadline; '+stderr)),18000);
    const {traces,userAgent,error,bounded,fragments}=await result;assert.equal(error,undefined);
    assert.match(userAgent,/Chrom(?:e|ium)\//);
    if(pkg){
      assert.equal(armed,0);assert.equal(traces.length,1);const [r]=traces;
      assert.equal(r.name,pkg.name);assert.equal(r.identity?.grants,pkg.receipt.grants);assert.equal(r.identity?.dedicated,true);
      assert.equal(r.identity.elf,sha(pkg.elf));assert.equal(r.identity.compiler,sha(compiler));
      assert.deepEqual(r.imports,onlyWrite);assert.equal(r.kind,'exit');assert.equal(r.status,37);
      checkEvents(r.writes,pkg.expected);
      console.log(JSON.stringify({...pkg.receipt,chromium:r.status,version,userAgent}));return;
    }
    const {stopped,restarted,large,shapeStop,shapeRestart,distinct}=fragments,armedWrite=[1,[...Buffer.from('ARM!\n')]],done=[1,[...Buffer.from('DONE\n')]];
    assert.equal(stopped.kind,'stop');assert.deepEqual(stopped.writes,[armedWrite]);
    assert.ok(stopped.armed>0 && stopped.observed>=stopped.armed && stopped.observed-stopped.armed<=64);
    assert.equal(restarted.kind,'exit');assert.equal(restarted.status,37);
    assert.deepEqual(restarted.writes,[armedWrite,done]);
    // The unchanged burst binds every placement but shares its native modules.
    const shared=restarted.work;
    assert.deepEqual([shared.requests,shared.units,shared.links,shared.compiled],[258,258,258,3]);
    assert.equal(shapeStop.kind,'stop');assert.deepEqual(shapeStop.writes,[armedWrite]);
    assert.ok(shapeStop.armed>0 && shapeStop.observed>=shapeStop.armed && shapeStop.observed-shapeStop.armed<=64);
    assert.equal(shapeRestart.kind,'exit');assert.equal(shapeRestart.status,37);
    assert.deepEqual(shapeRestart.writes,[armedWrite,done]);
    assert.ok(shapeRestart.work.links>=1024);
    assert.ok(shapeRestart.work.compiled<shapeRestart.work.links/2,'test must exercise reused compiled shapes');
    assert.equal(large.kind,'exit');assert.equal(large.status,37);assert.deepEqual(large.writes,[]);
    assert.ok(large.sizes.some(n=>n>4096),'large fragment must use the asynchronous compiler');
    assert.equal(distinct.kind,'exit');assert.equal(distinct.status,37);
    assert.deepEqual(distinct.writes,[[1,distinctExpected]]);
    assert.ok(distinct.work.links>=distinctBlockCount);
    assert.ok(distinct.work.compiled>64);
    assert.deepEqual(bounded,{freshNonce:replayRecipe.fresh,accepted:[5,11,3],fresh:37,retiredReturned:0,staleWaiters:0,lateAccepted:false,
      observed:[{kind:'error',name:'RangeError'},{kind:'exit',status:71},{kind:'exit',status:72}]});
    assert.equal(armed,1);assert.deepEqual(traces.map(r=>r.name),['stdio','illegal','noread','header','spin','stdio']);
    for(const [i,r]of traces.entries()){
      assert.equal(r.index,i);assert.equal(r.identity?.dedicated,true);assert.equal(r.identity?.elf,sha(bin[r.name]));assert.equal(r.identity?.compiler,sha(compiler));
      if(r.name!=='header')assert.deepEqual(r.imports,onlyWrite);
      if(r.name==='stdio'){assert.equal(r.kind,'exit');assert.equal(r.status,native.status);assert.deepEqual(r.writes,writes);assert.deepEqual(r.work,{requests:1,units:1,decoded:2,emitted:2,compiled:1,links:1})}
      else if(r.name==='spin'){assert.equal(r.kind,'watched-timeout');assert.deepEqual(r.writes,[[2,[84]]])}
      else{assert.equal(r.kind,'rejected');assert.equal(r.stage,r.name==='header'?'translate':'run');assert.equal(r.error,r.name==='header'?'RangeError':'RuntimeError');assert.deepEqual(r.writes,[])}
    }
    console.log(JSON.stringify({version,userAgent,compiler:sha(compiler),elf:sha(bin.stdio),native:{status:37,stdout:[...native.stdout],stderr:[...native.stderr]},nativeReadFallthrough:nativeRead.status,node:{status:nodeStatus,writes},browser:traces.map(({name,kind,stage,error,status,writes})=>({name,kind,stage,error,status,writes})),bounded,externallyArmedTimeoutMs:armMs}));
  }finally{
    clearTimeout(deadline);
    if(child?.pid){try{process.kill(-child.pid,'SIGTERM')}catch{};if(child.exitCode===null&&child.signalCode===null)await Promise.race([once(child,'exit').catch(()=>{}),new Promise(r=>setTimeout(r,500))]);try{process.kill(-child.pid,'SIGKILL')}catch{}}
    if(server){server.closeAllConnections();server.close()}
    rmSync(scratch,{recursive:true,force:true,maxRetries:3,retryDelay:100});
  }
}
// Package acceptance is an executable witness, not a filterable node:test case.
if(process.argv[2]==='--package-shell') await witness(process.argv[3],process.argv[4],process.argv[5]);
else test('isolated Chromium module Worker: real ELF byte contract, explicit negatives, external timeout and fresh restart',()=>witness());
