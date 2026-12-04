import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {createReadStream, readFileSync, statSync} from 'node:fs';
import {createServer} from 'node:http';
import {extname, resolve, sep} from 'node:path';
import test from 'node:test';
import {chromium, expect, type Browser, type BrowserContext} from '@playwright/test';
import {App} from './app.ts';

// Operate the real Vite-built system profile through the real Runtime
// page. No Forge/Remote stub or alternate terminal transport.
test('WHY Runtime opens one authenticated stock Linux tty, only after explicit admission',
  {timeout: 1_050_000}, async () => {
    const site = process.env.WHY_SYSTEM_CONSOLE_SITE, binary = process.env.RICEBOX_STARTER_CHROME;
    assert(site && binary, 'Supply the opt-in Vite build and Chromium executable');
    const dir = resolve(site);
    const entry='/ricebox-js/distribution/runtime/published-worker.js', manifest='/ricebox/system/release.json';
    const requests: string[] = [], mime: Record<string, string> = {'.html':'text/html','.js':'text/javascript','.json':'application/json','.css':'text/css','.wasm':'application/wasm',
      '.svg':'image/svg+xml','.png':'image/png','.woff2':'font/woff2'};
    const forbidden=/(?:^|\/)(?:muk\.json|webroot|guest-worker\.js|root\.js|tslinux|translate\.worker\.js)(?:$|\/)/;
    let tamper=true;
    const loop=createServer((req,res)=>{
      const path = new URL(req.url ?? '/', 'http://localhost').pathname;
      requests.push(path);
      res.setHeader('Cross-Origin-Opener-Policy','same-origin');
      res.setHeader('Cross-Origin-Embedder-Policy','require-corp');
      res.setHeader('Cache-Control','no-store');
      try {
        const file=resolve(dir,'.'+(path==='/'?'/index.html':path));
        if (!file.startsWith(dir+sep) || !statSync(file).isFile()) return res.writeHead(404).end();
        const {size}=statSync(file), m=req.headers.range?.match(/^bytes=(\d+)-(\d+)$/);
        if (req.headers.range&&(!m||+m[2]>=size||+m[1]>+m[2])) return res.writeHead(416).end();
        const start = m ? +m[1] : 0, end = m ? +m[2] : size - 1;
        res.writeHead(m?206:200,{'Content-Type':mime[extname(file)]??'application/octet-stream',
          'Content-Length':end-start+1,...(m?{'Content-Range':'bytes '+start+'-'+end+'/'+size}:{})});
        if (path===manifest && tamper) {
          const bytes=readFileSync(file);bytes[0]^=1;return res.end(bytes);
        }
        const stream=createReadStream(file,{start,end});
        res.once('close',()=>stream.destroy());stream.once('error',error=>res.destroy(error));stream.pipe(res);
      } catch {if (!res.headersSent) res.writeHead(404).end();else res.destroy();}
    });
    await new Promise<void>((ready, reject) => loop.listen(0, '127.0.0.1', ready).once('error', reject));
    const address = loop.address();
    assert(address && typeof address !== 'string');
    const url = 'http://127.0.0.1:'+address.port+'/';
    let browser: Browser | undefined, context: BrowserContext;
    try {
      browser=await chromium.launch({executablePath:binary,headless:true,chromiumSandbox: process.env.RICEBOX_STARTER_CHROME_NO_SANDBOX !== '1',
        args:['--disable-gpu','--in-process-gpu','--disable-software-rasterizer','--disable-dev-shm-usage','--disable-background-networking']});
      context=await browser.newContext({baseURL:url});
      await context.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort());
      await context.addInitScript(path=>{
        // Passive recording of the one actual published guest owner.
        const log = {requests: [] as {type: string; keys: string[]}[],
          receipts: [] as {type: string; status?: number}[], output: ''};
        Object.assign(globalThis, {systemWitness: log});
        const WorkerClass=globalThis.Worker, decode=new TextDecoder();
        globalThis.Worker=class extends WorkerClass {
          private system = false;
          constructor(url: string | URL, options?: WorkerOptions) {
            super(url,options);
            if (new URL(url,location.href).pathname!==path) return;
            this.system=true;
            this.addEventListener('message',({data})=>{
              if (data.type==='output') log.output=(log.output+decode.decode(data.bytes,{stream:true})).slice(-8192);
              else log.receipts.push(data.type==='exit'?{type:data.type,status:data.status}:{type:data.type});
            });
          }
          postMessage(message: {type: string}, options?: Transferable[] | StructuredSerializeOptions) {
            if (this.system) log.requests.push({type:message.type,keys:Object.keys(message).sort()});
            return Array.isArray(options) ? super.postMessage(message, options) : super.postMessage(message, options);
          }
        };
      },entry);
      const page=await context.newPage();
      async function arm() {
        const app=new App(page);
        await app.open();
        await app.runtime.open('Environments');
        const card=page.getByRole('region',{name:'Linux system console'});
        await expect(card).toBeVisible();
        const input=card.getByRole('textbox',{name:'Linux console input'});
        const status=card.getByRole('status');
        await expect(input).toBeDisabled();
        assert.equal(requests.filter(url=>url===entry).length,0);
        await card.getByRole('button',{name:'Open Linux console'}).click();
        await expect(input).toBeDisabled();
        await input.evaluate(element => (element as HTMLInputElement).focus());
      await page.keyboard.press('x');
        return {card,input,status};
      }
      const get = () => page.evaluate(() => (globalThis as typeof globalThis & {systemWitness: {
        requests: {type: string; keys: string[]}[]; receipts: {type: string; status?: number}[]; output: string;
      }}).systemWitness);
      let refs=await arm();
      await expect(refs.status).toHaveAttribute('data-phase','error',{timeout:12000});
      await expect(refs.status).toHaveText(/SHA-256|pin|manifest|digest|identity/i);
      assert.equal(requests.filter(url=>url===entry).length,1);
      assert.equal(requests.filter(url=>url===manifest).length,1);
      assert(!requests.some(path=>path.endsWith('.object') || forbidden.test(path)));
      assert.deepEqual((await get()).requests.filter(m=>m.type==='input'),[]);
      console.log('WHY Runtime actual UI: wrong capsule pin rejected before guest objects, no second owner or input.');
      tamper=false;requests.length=0;
      refs=await arm();
      await expect(refs.status).toHaveText('Booting Linux…',{timeout:30000});
      await expect(refs.input).toBeDisabled();
      assert.deepEqual((await get()).requests.filter(message => message.type === 'input'), []);
      await expect(refs.status).toHaveAttribute('data-phase','ready',{timeout:900000}).catch(async error=>{
        const evidence=await get();
        throw new Error((await refs.status.textContent()) + '\n' + evidence.output,{cause:error});
      });
      console.log('WHY Runtime actual UI received guest READY; now sending nonce.');
      const nonce=randomUUID();
      await refs.input.focus();
      await page.keyboard.insertText("printf '\\nWHY-SYSTEM %s\\n' '" + nonce + "'; exit 37");
      await refs.input.press('Enter');
      const marker='WHY-SYSTEM '+nonce;
      await expect.poll(async ()=> (await refs.card.locator('.vt-row').allTextContents()).map(row=>row.trim()).includes(marker),
        {timeout:60000}).toBe(true).catch(async error => { throw new Error(JSON.stringify(await get()), {cause: error}); });
      await expect(refs.status).toHaveText('Linux guest exited (wait status 9472).',{timeout:20000});
      await expect(refs.input).toBeDisabled();
      const now=await get();
      assert.deepEqual(now.receipts,[{type:'boot-assets'},{type:'ready'},{type:'output-boundary'},
        {type:'exit',status:9472},{type:'retiring'}]);
      assert.deepEqual(now.requests[0],{type:'activate',keys:['cols','releaseSha256','rows','type']});
      assert(now.requests.every(r=>['activate','input','drained','retire'].includes(r.type)));
      assert.equal(requests.filter(url=>url===entry).length,1);
      assert(requests.includes(manifest)&&requests.some(p=>p.endsWith('initramfs.object')));
      assert(!requests.some(path=>forbidden.test(path)));
      console.log(JSON.stringify({explicitWhyRuntime:true,linux:true,oneSystemWorker:true,realNonce:true,status:9472,noLegacy:true}));
    } finally {
      await browser?.close();
      loop.closeAllConnections();
      await new Promise(resolve=>loop.close(resolve));
    }
  });
