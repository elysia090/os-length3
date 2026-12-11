// Dedicated package acceptance, no compiler, BusyBox, or browser substitutes.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';
import {chromium} from 'playwright';
import {exercise} from './busybox-files.mjs';

const pin = '5b10f1705ad5250b74aa56548d72263db52c9737061db005c8186c8c295e4d63';
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
if (!process.argv[2] || !process.env.SODS_WASM) throw Error('Set BUSYBOX_ELF and build Sods first (make check-files-package)');
const elf = new Uint8Array(readFileSync(process.argv[2])), compiler = new Uint8Array(readFileSync(process.env.SODS_WASM));
assert.equal(sha(elf), pin, 'wrong original Ricebox BusyBox');
const input = Uint8Array.from([0,1,2,127,128,255,...new TextEncoder().encode('packaged-BusyBox-Cat-Input\n')]);
function linux() {
  const folder=mkdtempSync(join(tmpdir(),'tslinux-package-'));
  const path=name=>join(folder,name);
  try {
    writeFileSync(path('busybox'),elf,{mode:0o700}); writeFileSync(path('stdin'),input);
    const descriptors=[openSync(path('stdin'),'r'),openSync(path('stdout'),'w+'),openSync(path('stderr'),'w+')];
    const status=[];
    try {
      for (const applet of ['true','cat']) {
        const child=spawnSync(path('busybox'),[applet],{argv0:'busybox',env:{},stdio:descriptors,timeout:5000});
        assert.ifError(child.error); assert.equal(child.signal,null);
        status.push(child.status);
      }
    } finally { for (const fd of descriptors) closeSync(fd); }
    return {status,stdout:[...readFileSync(path('stdout'))],stderr:[...readFileSync(path('stderr'))]};
  } finally { rmSync(folder,{force:true,recursive:true}); }
}
const native=linux(); assert.deepEqual(native,{status:[0,0],stdout:[...input],stderr:[]});
const node=await exercise(compiler,elf,input);
for (const [field,value] of Object.entries(native)) assert.deepEqual(node[field],value,field);
assert.deepEqual(node.offsets,[input.length,input.length,0]); assert.ok(node.code.units>0);
const worker=(await build({entryPoints:[fileURLToPath(new URL('busybox-files-worker.mjs',import.meta.url))],
  bundle:true,write:false,platform:'browser',format:'esm'})).outputFiles[0].contents;
const server=createServer((req,res)=>{
  if (req.url==='/') res.writeHead(200,{'content-type':'text/html'}).end('<!doctype html><title>TSLinux Worker</title>');
  else if (req.url==='/worker.mjs') res.writeHead(200,{'content-type':'application/javascript'}).end(worker);
  else res.writeHead(404).end();
});
await new Promise((ok,fail)=>{server.once('error',fail);server.listen(0,'127.0.0.1',ok);});
let browser;
try {
  browser=await chromium.launch({headless:true,...(process.env.CHROMIUM_PATH && {executablePath:process.env.CHROMIUM_PATH})});
  const page=await browser.newPage(); await page.goto('http://127.0.0.1:'+server.address().port);
  // Requesting the file bytes through browser fetch avoids moving a
  // megabyte as JSON. They are mounted at this witness's loopback only.
  const data={compiler,elf,input};
  for (const [name,bytes] of Object.entries(data))
    await page.route('**/inputs/'+name,route=>route.fulfill({contentType:'application/octet-stream',body:Buffer.from(bytes)}));
  const result=await page.evaluate(async()=>{
    const buffer=async name=>new Uint8Array(await (await fetch('/inputs/'+name)).arrayBuffer());
    const [compiler,elf,input]=await Promise.all(['compiler','elf','input'].map(buffer));
    return new Promise((ok,fail)=>{
      const worker=new Worker('/worker.mjs',{type:'module'});
      const timer=setTimeout(()=>{worker.terminate();fail(Error('module Worker timed out'));},15000);
      const close=()=>{clearTimeout(timer);worker.terminate();};
      worker.onmessage=({data})=>{close(); data.error?fail(Error(data.error)):ok(data.result);};
      worker.onerror=e=>{close();fail(Error(e.message));};
      worker.postMessage({compiler,elf,input},[compiler.buffer,elf.buffer,input.buffer]);
    });
  });
  assert.deepEqual(result,node);
  console.log(JSON.stringify({elf:sha(elf),compiler:sha(compiler),chromium:browser.version(),native,node,worker:result}));
} finally { await browser?.close(); await new Promise(ok=>server.close(ok)); }
