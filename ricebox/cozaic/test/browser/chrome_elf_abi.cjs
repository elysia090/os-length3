'use strict';
const fs = require('node:fs'), path = require('node:path'), http = require('node:http');
const cp = require('node:child_process'), {createHash} = require('node:crypto');
const {chromium} = require(process.env.PLAYWRIGHT || 'playwright');
const {COZAIC_WASM, COZAIC_CLI, OUT_DIR} = process.env;
if (!COZAIC_WASM || !COZAIC_CLI || !OUT_DIR) throw Error('set COZAIC_WASM, COZAIC_CLI and OUT_DIR');
const wasm = fs.readFileSync(COZAIC_WASM);
const sha = b => createHash('sha256').update(b).digest('hex');
const worker = fs.readFileSync(path.join(__dirname,'raw_compiler_worker.js'));
const outDir = path.resolve(OUT_DIR);
const diagnostic = process.env.JIT === 'tf' || process.env.JIT === 'default';
const sources = process.argv.slice(2);
if (!sources.length) throw Error('usage: node browser/chrome_elf_abi.cjs INPUT.c ...');
const native = path.resolve(COZAIC_CLI);
const cases = sources.map(p => ({p:path.resolve(p),name:path.basename(p,'.c'),bytes:fs.readFileSync(p)}));
const routes = {
  '/': ['text/html','<!doctype html><title>Cozaic Worker ELF proof</title>'],
  '/cozaic.wasm':['application/wasm',wasm],
  '/worker.js':['text/javascript',worker],
};
async function main() {
  fs.mkdirSync(outDir,{recursive:true});
  const server = http.createServer((req,res) => {
    const spec = routes[req.url];
    if (!spec) {res.writeHead(404);return res.end();}
    res.writeHead(200,{'Content-Type':spec[0]});res.end(spec[1]);
  });
  await new Promise(r=>server.listen(0,'127.0.0.1',r));
  let browser;
  try {
    const opts = ['--no-sandbox','--disable-dev-shm-usage'];
    if (diagnostic) opts.push('--js-flags='+ (process.env.JIT==='tf'?'--no-liftoff --no-wasm-inlining ':'')+'--perf-prof --perf-prof-path='+outDir);
    browser = await chromium.launch({executablePath:process.env.CHROME,args:opts});
    const ctx = await browser.newContext({serviceWorkers:'block'}), page = await ctx.newPage();
    const requests=[];
    ctx.on('request',req=>requests.push(new URL(req.url()).pathname));
    await page.goto('http://127.0.0.1:'+server.address().port);
    await page.evaluate(()=>{
      const w = new Worker('/worker.js',{type:'module'});
      globalThis.traffic = {sent: 0, received: 0};
      globalThis.next = data => new Promise((resolve,reject)=>{
        const t=setTimeout(()=>{w.terminate();reject(Error('worker timed out'));},20000);
        w.onmessage=({data})=>{++traffic.received;clearTimeout(t);resolve({...data,bytes:data.bytes?[...data.bytes]:undefined});};
        w.onerror=e=>{clearTimeout(t);reject(Error(e.message));};
        if(data.source)data.source=new Uint8Array(data.source).buffer;
        ++traffic.sent;
        w.postMessage(data,data.source?[data.source]:[]);
        if(data.source?.byteLength)throw Error('compiler input did not transfer ownership');
      });
    });
    const send = data => page.evaluate(data=>globalThis.next(data),data);
    let init, coldTraffic;
    const rows=[];
    for (const s of cases) {
      const op=path.join(outDir,s.name+'.native.o');
      cp.execFileSync(native,['-c',s.p,'-o',op],{stdio:'inherit'});
      const result = await send({kind:'compile',source:[...s.bytes]});
      if(result.kind!=='artifact') throw Error(s.name+': '+JSON.stringify(result));
      if(!rows.length){
        init = result.startup;
        coldTraffic = await page.evaluate(()=>globalThis.traffic);
        if(!init || init.imports.length || coldTraffic.sent!==1 || coldTraffic.received!==1)
          throw Error('first compile did not publish in exactly one round trip');
      } else if(result.startup) throw Error('resident compiler restarted');
      const browserBytes = Buffer.from(result.bytes), nativeBytes = fs.readFileSync(op);
      if(!browserBytes.equals(nativeBytes)) throw Error(s.name+': browser/native object mismatch');
      if(!browserBytes.subarray(0,6).equals(Buffer.from([0x7f,0x45,0x4c,0x46,2,1])))throw Error('not ELF64 little endian');
      fs.writeFileSync(path.join(outDir,s.name+'.o'),browserBytes);
      rows.push({name:s.name,n:s.bytes.length,m:browserBytes.length,sha256:sha(browserBytes),firstWallMs:result.wallMs,byteParity:true});
      if (diagnostic||process.env.MEASURE) {
        const bench=await send({kind:'bench',source:[...s.bytes],warm:16,groups:63,iters:8});
        if(bench.kind!=='bench'||!Buffer.from(bench.bytes).equals(nativeBytes)) throw Error('repeated object mismatch '+s.name);
        rows.at(-1).wallUsAverages=bench.samples;
      }
    }
    const bad = await send({kind:'compile',source:[...Buffer.from('int invalid(void) { # }')]});
    if(bad.kind!=='reject' || bad.bytes || bad.startup) throw Error('invalid input accepted or replayed a previous result');
    const again=await send({kind:'compile',source:[...cases[0].bytes]});
    if(again.kind!=='artifact'||sha(Buffer.from(again.bytes))!==rows[0].sha256)throw Error('repeat mismatch');
    console.log(JSON.stringify({chrome:browser.version(),compilerWasm:{bytes:wasm.length,sha256:sha(wasm)},
      tier:diagnostic?process.env.JIT:'default ordinary flags',init,coldTraffic,requests,diagnostic:bad,rows,repeatEqual:true},null,2));
  } finally {
    if(browser)await browser.close();
    server.close();
  }
}
main().catch(e=>{console.error(e);process.exitCode=1;});
