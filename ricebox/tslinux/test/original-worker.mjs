// Every call creates an actual browser Worker. Only the supplied local input
// bytes and compiled test entry are served on this short-lived loopback port.
import {createServer} from 'node:http';
import {build} from 'esbuild';
import {chromium} from 'playwright';
import {fileURLToPath} from 'node:url';

export async function withOriginalWorker(compiler,inputs,check) {
  const worker=(await build({entryPoints:[fileURLToPath(new URL('./granted-worker.mjs',import.meta.url))],
    bundle:true,platform:'browser',format:'esm',write:false})).outputFiles[0].contents;
  const routes=new Map([['/',['text/html','<!doctype html><title>Original process</title>']],
    ['/worker.mjs',['application/javascript',worker]],['/compiler',['application/wasm',compiler]],...Object.entries(inputs).map(([name,bytes])=>['/elf/'+name,['application/octet-stream',bytes]])]);
  const server=createServer((req,res)=>{
    const row=routes.get(req.url);row?res.writeHead(200,{'content-type':row[0]}).end(row[1]):res.writeHead(404).end();
  });
  await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});let browser;
  try {
    browser=await chromium.launch({executablePath:process.env.CHROMIUM_EXECUTABLE,headless:true});
    const page=await browser.newPage();
    await page.goto('http://127.0.0.1:'+server.address().port);
    const execute=options=>page.evaluate(async desc=>{
      const get=async path=>{const r=await fetch(path);if(!r.ok)throw Error('missing authenticated test input');return new Uint8Array(await r.arrayBuffer());};
      const [compiler,objects]=await Promise.all([get('/compiler'),Promise.all(desc.names.map(async entry=>{
        const name=entry.input ?? (desc.names.length===1 ? desc.input : null);
        if(!name)throw Error('input name required for each dynamic object');
        return {...entry,bytes:await get('/elf/'+name)};
      }))]);
      return new Promise((resolve,reject)=>{
        const worker=new Worker('/worker.mjs',{type:'module'});
        const timer=setTimeout(()=>{worker.terminate();reject(Error('dedicated Worker timeout'));},55000);
        const close=()=>{clearTimeout(timer);worker.terminate();};
        worker.onmessage=({data})=>{close();resolve(data);};
        worker.onerror=e=>{close();reject(Error(e.message));};
        worker.postMessage({...desc,compiler,objects},[compiler.buffer,...objects.map(o=>o.bytes.buffer)]);
      });
    },options);
    return await check(execute,browser.version());
  } finally {await browser?.close();await new Promise(resolve=>server.close(resolve));}
}
