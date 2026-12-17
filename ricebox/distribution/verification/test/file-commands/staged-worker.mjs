// The actual source producer's files, handed through the same checked visitor
// as a normal static site. No expanded guest, old translation or permissive
// whole-pack response is served. Launch this witness without external network.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {createServer} from 'node:http';
import {fileURLToPath} from 'node:url';
import {chromium} from 'playwright';
import {build} from 'esbuild';
import {visitDistributionAssets} from '../../../deployment/local.ts';
import {entriesOf,LINE} from '../../../format/pack.ts';

const hash=b=>createHash('sha256').update(b).digest('hex');
export async function checkStagedWorker({directory,argument,program,sourcePin,status,stdout,stderr}) {
  const site=new Map(), requests=[];
  const {about,descriptor,index}=visitDistributionAssets(directory,{base:'release'},(name,data)=>site.set('/'+name,data));
  const file=index.files.find(f=>f.path===program),pack=index.packs[file.pack],codec=index.originalFileCodec;
  assert.ok(codec);assert.ok(!file.raw);assert.equal(hash(site.get('/release/'+codec.license.path)),codec.license.sha256);
  const packPath='/release/packs/'+pack.name,complete=site.get(packPath);site.delete(packPath);
  const ranges=[[0,entriesOf(index)[file.pack].size*LINE],[file.at,file.len]];
  const permitted=new Set(['/release/webroot.json','/release/'+descriptor.path,
    '/release/'+index.translator.path,'/release/'+codec.module.path]);
  // Bundle a checked-in Worker caller using the repository's locked tool.
  // No entry code is synthesized, and nothing is written into the release.
  const built=await build({entryPoints:[fileURLToPath(new URL('real-stage.worker.mjs',import.meta.url))],
    bundle:true,format:'esm',platform:'browser',target:'es2022',external:['node:*'],write:false});
  assert.equal(built.outputFiles.length,1);
  const stage=new Map([['/',Buffer.from('<!doctype html><title>Ricebox file command</title>')],
    ['/worker.mjs',built.outputFiles[0].contents]]),got=[];
  const server=createServer((req,res)=>{
    if(req.url===packPath) {
      const r=ranges.find(([at,len])=>req.headers.range==='bytes='+at+'-'+(at+len-1));
      if(!r)return res.writeHead(416).end();
      const [at,len]=r;got.push(r);return res.writeHead(206,{'content-length':len,'content-range':`bytes ${at}-${at+len-1}/${complete.length}`}).end(complete.subarray(at,at+len));
    }
    if(permitted.has(req.url)){requests.push(req.url);return res.writeHead(200,{'content-type':'application/octet-stream'}).end(site.get(req.url));}
    const b=stage.get(req.url);if(!b)return res.writeHead(404).end();
    res.writeHead(200,{'content-type':req.url==='/'?'text/html':'text/javascript','content-security-policy':"default-src 'self'; connect-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'"}).end(b);
  });
  let browser;
  try {
    await new Promise((ok,fail)=>{server.once('error',fail);server.listen(0,'127.0.0.1',ok);});
    browser=await chromium.launch({headless:true,...(process.env.CHROMIUM_PATH&&{executablePath:process.env.CHROMIUM_PATH})});
    const page=await browser.newPage();await page.goto('http://127.0.0.1:'+server.address().port);
    const result=await page.evaluate(input=>new Promise((ok,fail)=>{
      const w=new Worker('/worker.mjs',{type:'module'}), finish=()=>{clearTimeout(t);w.terminate();};
      const t=setTimeout(()=>{finish();fail(Error('Worker timed out'));},15000);
      w.onmessage=({data})=>{finish();data.failure?fail(Error(data.failure)):ok(data)}; w.onerror=e=>{finish();fail(Error(e.message))}; w.postMessage(input);
    }),{pin:about.index.sha256,program,sourcePin,argument});
    assert.deepEqual(result,{status:[status,status],out:[...stdout,...stdout],err:[...stderr,...stderr],offset:[stdout.length*2,stderr.length*2]});
    assert.deepEqual(got,ranges);
    assert.equal(requests.length,permitted.size);assert.deepEqual(new Set(requests),permitted);
    return {mode:'staged-original',chromium:browser.version(),index:descriptor.sha256,compiler:index.translator.wasm,
      codec:codec.module.sha256,license:codec.license.sha256,sdkNotice:codec.sdkNotice.sha256,program:sourcePin,ranges:got,status:result.status,
      stdoutPerRun:stdout.length,stderrPerRun:stderr.length};
  } finally {await browser?.close();if(server.listening)await new Promise(ok=>server.close(ok));}
}
