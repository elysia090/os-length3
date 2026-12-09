// Positive oracle: two ordinary original processes per fixture, then the
// same workloads in a real dedicated browser Worker. No fixtures from the
// checkout can substitute for either pinned external executable.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';
import {chromium} from 'playwright';
import {grantProgram} from './grant-program.mjs';

const fixtures = {
  jq: {digest:'457848aca4c3278e5bbe83f979c8c735e7fac45b4291bc93c75c0579f24b46cf',
    tls:'df3f619804a92fdb4057192dc43dd748ea778adc52bc498ce80524c014b81119', args:['.value + 17'],
    stdin:['{"value":20}\n','{"value":3}\n'], stdout:['37\n','20\n'], status:[0,0]},
  rg: {digest:'5aff6d3c441e86045e379d493eb149da64c40add0cec3edc9b214629feba8dcd',
    tls:'f24f7ca9a3cadf4f1af1e29a4fe968340d0446372b2d30a2a5c8ddb5341fba3b',
    args:['--no-config','--color','never','-o','needle','-'],
    stdin:['one\nneedle\n','no hits here\n'], stdout:['needle\n',''], status:[0,1]},
};
const [name,target]=process.argv.slice(2), f=fixtures[name];
if (!Object.hasOwn(fixtures,name) || !target || !process.env.SODS_WASM)
  throw Error('Usage: SODS_WASM=compiler.wasm node original-tls.mjs jq|rg /path/to/original');
const sha=b=>createHash('sha256').update(b).digest('hex'), path='/usr/bin/'+name;
const elf=new Uint8Array(readFileSync(target)), compiler=readFileSync(process.env.SODS_WASM);
assert.equal(sha(elf),f.digest);
function native(input) {
  const out=spawnSync(target,f.args,{input,env:{},timeout:5000});
  assert.ifError(out.error);assert.equal(out.signal,null);
  return {status:out.status,stdout:out.stdout.toString(),stderr:out.stderr.toString()};
}
const posix=f.stdin.map(native);
assert.deepEqual(posix,f.stdout.map((stdout,i)=>({status:f.status[i],stdout,stderr:''})));
const watch=spawnSync('gdb',['-q','-nx','-batch','-x',fileURLToPath(new URL('./original-tls.gdb',import.meta.url)),'--args',target,...f.args],
  {input:f.stdin[0],encoding:'utf8',timeout:12000});
assert.ifError(watch.error);assert.equal(watch.status,0,watch.stderr);
const audit=watch.stdout.split('\n').filter(l=>l.startsWith('TLS_'));
assert(audit.some(l=>l.startsWith('TLS_INIT '+name+' ') && l.includes('native '+f.tls+' elf '+f.tls+' equal True')));
if(name==='rg') assert(audit.some(l=>l.startsWith('TLS_MODULE_ACCESS rg offset 904 ')));

const argv=[path,...f.args], bytes=s=>[...Buffer.from(s)];
const desc={names:[{path,digest:f.digest}],path,argv,staticPie:true,observeTls:true,stdin:bytes(f.stdin[0]),
  pair:{argv,stdin:bytes(f.stdin[1])}};
function verify(report) {
  assert.equal(report.live,2);assert.equal(report.backings,2);assert.equal(report.pids,2);
  for(const [i,row] of report.results.entries()) {
    const {tls,...rest}=row,n=posix[i];
    assert.deepEqual(rest,{status:n.status,stdout:bytes(n.stdout),stderr:[],offsets:[Buffer.byteLength(n.stdout),0]});
    assert.equal(tls.initialSha256,f.tls);assert.equal(tls.fsSets,1);
    if(name==='rg') {assert(tls.reads.includes(904));assert(tls.writes.includes(904));assert.equal(tls.changed,true);}
  }
  return report;
}
const userData={...desc,objects:[{...desc.names[0],bytes:elf}],compiler};
const node=verify(await grantProgram(userData));
await assert.rejects(grantProgram({...userData,pair:undefined,observeTls:false,deny:'source'}),error=>error.errno===13);

const worker=(await build({entryPoints:[fileURLToPath(new URL('./granted-worker.mjs',import.meta.url))],
  bundle:true,platform:'browser',format:'esm',write:false})).outputFiles[0].contents;
const routes=new Map([['/',['text/html','<!doctype html><title>Original TLS binary</title>']],
  ['/worker.mjs',['application/javascript',worker]],['/compiler',['application/wasm',compiler]],['/elf',['application/octet-stream',elf]]]);
const server=createServer((req,res)=>{
  const row=routes.get(req.url);row?res.writeHead(200,{'content-type':row[0]}).end(row[1]):res.writeHead(404).end();
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));let browser;
try {
  browser=await chromium.launch({executablePath:process.env.CHROMIUM_EXECUTABLE,headless:true});
  const page=await browser.newPage();
  await page.goto('http://127.0.0.1:'+server.address().port);
  const execute=options=>page.evaluate(async desc=>{
    const get=async path=>new Uint8Array(await(await fetch(path)).arrayBuffer());
    const [compiler,bytes]=await Promise.all([get('/compiler'),get('/elf')]);
    return new Promise((resolve,reject)=>{
      const worker=new Worker('/worker.mjs',{type:'module'});
      const timer=setTimeout(()=>{worker.terminate();reject(Error('dedicated Worker timeout'));},55000);
      const close=()=>{clearTimeout(timer);worker.terminate();};
      worker.onmessage=({data})=>{close();resolve(data);};
      worker.onerror=e=>{close();reject(Error(e.message));};
      worker.postMessage({...desc,compiler,objects:[{...desc.names[0],bytes}]},[compiler.buffer,bytes.buffer]);
    });
  },options);
  const positive=await execute(desc);assert.ok(!positive.error,positive.error);
  const actual=verify(positive.result);
  const denied=await execute({...desc,pair:undefined,observeTls:false,deny:'source'});assert.equal(denied.errno,13);
  console.log(JSON.stringify({objects:desc.names,compiler:sha(compiler),native:posix,audit,node,chrome:browser.version(),worker:actual,
    refusedMissingExec:{node:13,worker:denied.errno}}));
} finally {await browser?.close();await new Promise(resolve=>server.close(resolve));}
