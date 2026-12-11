// Execute the original interpreter and ordinary DSO; an x86 image must never
// be rewritten to remove a dependency. An unsupported libc profile stays red.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {grantProgram} from './grant-program.mjs';
import {withOriginalWorker} from './original-worker.mjs';

const main='/usr/bin/ricebox-pie-fixture';
const pinnedMusl = new Map(readFileSync(new URL('./fixtures/dynamic/musl-files.sha256',import.meta.url),'utf8')
  .trim().split('\n').map(line=>{const [digest,path]=line.split('  ');return ['/'+path,digest];}));
const known={
  musl:{lib:'/usr/lib',loader:'libc.so',interp:'/lib/ld-musl-x86_64.so.1',hashes:[
    pinnedMusl.get(main),pinnedMusl.get('/usr/lib/libc.so'),pinnedMusl.get('/usr/lib/libricebox-pie-fixture.so.1')]},
  debian:{lib:'/usr/lib/x86_64-linux-gnu',loader:'ld-linux-x86-64.so.2',interp:'/lib64/ld-linux-x86-64.so.2',hashes:[
    '4cb73f5f8dae0e889fa0bed3b91ff17f36b273f551feade8bc56466d44ce0491',
    '8642358c60bdf4579911381070c69cc7b1a447809b73d483ce799c4421609d21',
    '867ce42bc5f3d3e3586f7bb358eb4ef2d9b274921ac00674ca1eb03786f70994',
    'cc7377e8816cefadbb4ee083f5387f67a4a883d90bc273160842a6ac075af662']},
};
const [profile,inputRoot]=process.argv.slice(2), f=known[profile];
if(!Object.hasOwn(known,profile)||!inputRoot||!process.env.SODS_WASM)
  throw Error('Usage: SODS_WASM=… node granted-libraries.mjs musl|debian /path/to/pinned-root');
const sha=x=>createHash('sha256').update(x).digest('hex'), compiler=new Uint8Array(readFileSync(process.env.SODS_WASM));
const interp=f.lib+'/'+f.loader, dso=f.lib+'/libricebox-pie-fixture.so.1', extra=f.hashes.length===4?[f.lib+'/libc.so.6']:[];
const objects=[main,interp,dso,...extra].map((path,i)=>{
  const bytes=new Uint8Array(readFileSync(join(resolve(inputRoot),path))), digest=sha(bytes);
  assert.equal(digest,f.hashes[i],path+' is not the pinned original');
  return {path,input:'object-'+i,bytes,digest};
});
const names=objects.map(({bytes,...meta})=>meta), inputs=Object.fromEntries(objects.map(o=>[o.input,o.bytes]));
const desc={names,links:[[f.interp,interp]],path:main,argv:[main,'check'],env:[],dynamicMain:true,observeGrants:true};
const tmp=mkdtempSync(join(tmpdir(),'sods-grants-')),helper=join(tmp,'native-grants');
const nativeCases=['positive','missing-library','wrong-library','replace-library','wrong-interpreter','source'];
const invalidSelection={
  'prepared-code':'prepared code cannot enter source-linked execution',
  'no-catalogue':'an explicit mapped library catalogue is required',
  'foreign-catalogue':'Mapped library catalogue belongs to another Vfs or is not authentic',
};
const cases=[...nativeCases,'retire-interpreter','retire-library',...Object.keys(invalidSelection)];
function native(variant) {
  // Fresh chroot per case, with exactly these original files. No host ld.so,
  // library cache, default search directory or prior sandbox can substitute.
  const root=join(tmp,variant),decoy='/comparison/decoy',replacement='/comparison/replacement';
  const put=(path,bytes)=>{const dest=join(root,path);mkdirSync(dirname(dest),{recursive:true});writeFileSync(dest,bytes,{mode:0o555});};
  for(const o of objects)put(o.path,o.bytes);
  put(decoy,objects[2].bytes);put(replacement,objects[2].bytes);
  mkdirSync(dirname(join(root,f.interp)),{recursive:true});symlinkSync(interp,join(root,f.interp));
  if(variant==='source')chmodSync(join(root,main),0o444);
  const allowed=[main,...(variant==='wrong-interpreter'?[]:[interp]),
    ...(variant==='missing-library'?[]:variant==='wrong-library'?[decoy]:[dso]),...extra];
  const child=spawnSync('unshare',['--user','--map-root-user','--mount','--net','--propagation','private','--',helper,root,
    main,dso,decoy,variant==='replace-library'?replacement:'-',...allowed],{stdio:['ignore','pipe','pipe','pipe'],timeout:12000});
  assert.ifError(child.error);assert.equal(child.signal,null);const audit=child.output[3].toString();
  const m=audit.match(/^abi=(\d+) library_errno=(\d+) decoy_errno=(\d+) replaced=(\d+)\n(?:exec_errno=(\d+)\n)?$/);
  assert(m,'Native inode policy did not run: '+child.stderr);assert(+m[1]>=1);
  const denied=['missing-library','wrong-library','replace-library'].includes(variant);
  assert.equal(+m[2],denied?13:0);assert.equal(+m[3],variant==='wrong-library'?0:13);assert.equal(+m[4],variant==='replace-library'?1:0);
  if(variant==='wrong-interpreter'||variant==='source'){assert.equal(+m[5],13);assert.equal(child.status,126);assert.equal(child.stdout.length+child.stderr.length,0);}
  else {
    assert.equal(m[5],undefined);assert.equal(child.status,denied?127:0,child.stderr.toString());
    assert.equal(child.stdout.toString(),denied?'':'dynamic-pie:42\n');
    if(denied){assert(child.stderr.toString().includes('libricebox-pie-fixture.so.1'));assert(child.stderr.length>0);}
    else assert.equal(child.stderr.length,0);
  }
  return {status:child.status,stdout:[...child.stdout],stderr:[...child.stderr],policy:{abi:+m[1],libraryErrno:+m[2],decoyErrno:+m[3],replaced:!!+m[4],...(m[5]?{execErrno:+m[5]}:{})}};
}
function verify(variant,row,reference) {
  const {grants,failure,...io}=row;
  if(Object.hasOwn(invalidSelection,variant)) {
    assert.deepEqual(failure,{name:'TypeError',message:invalidSelection[variant]});assert.equal(grants.entry,null);
    assert.deepEqual(io,{stdout:[],stderr:[],offsets:[0,0]});
  } else if(variant==='wrong-interpreter'||variant==='source') {
    assert.equal(failure?.errno,reference.policy.execErrno);assert.equal(grants.entry,null);
    assert.deepEqual(io,{stdout:[],stderr:[],offsets:[0,0]});
  } else if(variant.startsWith('retire-')) {
    assert(failure?.message.includes('mapped code changed during execution'),JSON.stringify(row));
    assert.equal(grants.revoked,variant==='retire-library'?dso:interp);
    assert.deepEqual(io,{stdout:[],stderr:[],offsets:[0,0]});
  } else {
    assert(!failure,JSON.stringify(failure));
    assert.deepEqual(io,{status:reference.status,stdout:reference.stdout,stderr:reference.stderr,offsets:[reference.stdout.length,reference.stderr.length]});
    assert.equal(grants.entry.path,interp);
    if(variant==='positive')for(const [role,path] of [['main',main],['interpreter',interp],['library',dso]])
      assert(grants.bindings.some(b=>b.role===role&&b.files.includes(path)),'no actual fetch for '+path);
    else assert(!grants.bindings.some(b=>b.role==='library'&&b.files.includes(dso)));
  }
  return row;
}
try {
  const cc=spawnSync(process.env.CC||'cc',['-std=c11','-O2','-Wall','-Wextra','-Werror',fileURLToPath(new URL('./dynamic-native.c',import.meta.url)),'-o',helper]);
  assert.ifError(cc.error);assert.equal(cc.status,0,cc.stderr.toString());
  const linux={},node={},worker={};
  for(const variant of cases) {
    if(nativeCases.includes(variant))linux[variant]=native(variant);
    const r=await grantProgram({...desc,deny:variant,compiler,objects});
    node[variant]=verify(variant,r,linux[variant]);
  }
  await withOriginalWorker(compiler,inputs,async(execute,chromium)=>{
    for(const variant of cases) {
      const r=await execute({...desc,deny:variant});
      assert.ok(!r.error,r.error);worker[variant]=verify(variant,r.result,linux[variant]);
      assert.deepEqual(worker[variant],node[variant]);
    }
    console.log(JSON.stringify({profile,objects:names,compiler:sha(compiler),chromium,linux,node,worker}));
  });
} finally {rmSync(tmp,{recursive:true,force:true});}
