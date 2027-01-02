// Actual browser Sessions, Runtime, repository controls, Rust/Wasm and IndexedDB. The guest Workers are
// controlled so an owner can arrive exactly while a confirmation is on screen; no Remote account is used.
import type {Page} from '@playwright/test';
import {createServer, type ViteDevServer} from 'vite';
import {fileURLToPath} from 'node:url';

export async function promptFixtureServer(): Promise<{server: ViteDevServer; origin: string}> {
  const server = await createServer({configFile: fileURLToPath(new URL('../../../app/vite.config.ts', import.meta.url)),
    root: fileURLToPath(new URL('../../../../', import.meta.url)), logLevel: 'silent',
    server: {host:'127.0.0.1',port:0,hmr:false,watch:null}, plugins:[{name:'owner-guest',configureServer(s) {
      s.middlewares.use((req,res,next) => {
        if (req.url?.split('?')[0] === '/owner-fixture') res.writeHead(200,{'content-type':'text/html'}).end('<!doctype html><title>Owners</title>');
        else if (req.url === '/api/auth/get-session') res.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify({user:{id:'test-user'},session:{token:'test-session'}}));
        else if (req.url?.split('?')[0] === '/owner-guest.js') res.writeHead(200,{'content-type':'text/javascript'}).end(`
          const enc=new TextEncoder(), out=text=>postMessage({type:'output',bytes:enc.encode(text)});
          onmessage=({data})=>{
            if(data.type==='start' && !location.search) out('fixture $ ');
            if(data.type==='input') postMessage({fixtureInput:new TextDecoder().decode(data.bytes)});
            if(data.type==='fixtureOutput') out(data.text);
          };`);
        else next();
      });
    }}]});
  await server.listen();
  const address = server.httpServer?.address();
  if (!address || typeof address==='string') throw Error('No test address');
  return {server, origin: 'http://127.0.0.1:' + address.port};
}

async function setup() {
  const load = (p:string) => import(p);
  const {look} = await load('/why/shipto/lifecycle.ts') as typeof import('../../../shipto/lifecycle.ts');
  const {store} = await load('/why/repo/repos.ts') as typeof import('../../../repo/repos.ts');
  const owner = await load('/why/app/pages/prompt/sessions.ts') as typeof import('../../../app/pages/prompt/sessions.ts');
  const term = await load('/why/app/pages/prompt/session.ts') as typeof import('../../../app/pages/prompt/session.ts');
  const {running} = await load('/why/app/pages/runtime/running.ts') as typeof import('../../../app/pages/runtime/running.ts');
  const {free} = await load('/why/device/space.ts') as typeof import('../../../device/space.ts');
  const {repoRow} = await load('/why/app/pages/remote/repo-row.ts') as typeof import('../../../app/pages/remote/repo-row.ts');
  const {loadState} = await load('/why/home/state.ts') as typeof import('../../../home/state.ts');
  const {core} = await load('/why/api/host.ts') as typeof import('../../../api/host.ts');
  const {setEnvironment} = await load('/why/api/client.ts') as typeof import('../../../api/client.ts');
  const connectLocal = async () => {
    setEnvironment({WHY_REMOTE:location.origin});
    await core('remote_connect',{url:location.origin});
    await loadState(['remote','sync']);
  };
  const {root} = await load('/why/prompt/userland.ts') as typeof import('../../../prompt/userland.ts');
  root.load = async () => ({about:{},root:{index:{},url:location.href},machine:{}} as unknown as Awaited<ReturnType<typeof root.load>>);
  const guests:Worker[]=[], inputs:string[][]=[], clipboard:string[]=[];
  Object.defineProperty(navigator, 'clipboard',{configurable:true,value:{writeText:async(s:string)=>{clipboard.push(s);}}});
  const Original=Worker;
  window.Worker=class extends Original {
    constructor(url:string|URL,options?:WorkerOptions) {
      if (!String(url).includes('/runtime/guest/guest.worker.ts')) {super(url,options);return;}
      super('/owner-guest.js'+location.search,{type:'module'});
      guests.push(this); const input:string[]=[]; inputs.push(input);
      this.addEventListener('message',e=>{if(e.data.fixtureInput) input.push(e.data.fixtureInput);});
    }
  };
  await store.create('fixture','empty'); await store.put('fixture','kept.bin',new Uint8Array([6,2,1]));
  const ctx={openRepo(){},openPrompt(){},go:async()=>{}} as unknown as import('../../../app/pages/kit/context.ts').Context;
  const runs=running(ctx); document.body.append(runs);
  /** The repo's row as the Remote's page lists it. */
  const row=(o:{remote?:boolean}={})=>{ document.body.append(repoRow(ctx,'fixture',{here:true,size:3,note:'',changed(){},...o})); };
  const start=(role:'left'|'agent')=>{ const shell=role==='left'?term.sessionFor('fixture'):term.agentSessionFor('fixture'); shell.begin(); return shell; };
  const f={store,look,owner,term,free,row,connectLocal,guests,inputs,clipboard,start,count:()=>runs.querySelectorAll('[data-run]').length};
  window.ownerFixture=f;
  return f;
}
declare global { interface Window { ownerFixture: Awaited<ReturnType<typeof setup>> } }
export async function openPromptFixture(page: Page, origin: string, actualShell = false) {
  await page.goto(origin+'/owner-fixture'+(actualShell?'?shell':''));
  await (await page.evaluateHandle(setup)).dispose();
}
