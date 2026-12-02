// Actual browser Sessions, Runtime, repository controls, Rust/Wasm and IndexedDB. The guest Workers are
// controlled so an owner can arrive exactly while a confirmation is on screen; no Remote account is used.
import {expect, test} from '@playwright/test';
import {createServer, type ViteDevServer} from 'vite';
import {fileURLToPath} from 'node:url';
import type {Context} from '../../app/pages/kit/context.ts';

let server: ViteDevServer, origin: string;
test.beforeAll(async () => {
  server = await createServer({configFile: fileURLToPath(new URL('../../app/vite.config.ts', import.meta.url)),
    root: fileURLToPath(new URL('../../../', import.meta.url)), logLevel: 'silent',
    server: {host:'127.0.0.1',port:0,hmr:false,watch:null}, plugins:[{name:'owner-guest',configureServer(s) {
      s.middlewares.use((req,res,next) => {
        if (req.url === '/owner-fixture') res.writeHead(200,{'content-type':'text/html'}).end('<!doctype html><title>Owners</title>');
        else if (req.url === '/api/auth/get-session') res.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify({user:{id:'test-user'},session:{token:'test-session'}}));
        else if (req.url === '/owner-guest.js') res.writeHead(200,{'content-type':'text/javascript'}).end(`
          const enc=new TextEncoder(), out=text=>postMessage({type:'output',bytes:enc.encode(text)});
          onmessage=({data})=>{
            if(data.type==='start') out('fixture $ ');
            if(data.type==='input') postMessage({fixtureInput:new TextDecoder().decode(data.bytes)});
            if(data.type==='fixtureOutput') out(data.text);
            if(data.type==='retire') postMessage({type:'retiring'});
          };`);
        else next();
      });
    }}]});
  await server.listen();
  const address = server.httpServer?.address();
  if (!address || typeof address==='string') throw Error('No test address');
  origin = 'http://127.0.0.1:' + address.port;
});
test.afterAll(async () => { await server?.close(); });

async function setup() {
  const load = (p:string) => import(p);
  const {store} = await load('/why/repo/repos.ts') as typeof import('../../repo/repos.ts');
  const owner = await load('/why/app/pages/bench/sessions.ts') as typeof import('../../app/pages/bench/sessions.ts');
  const term = await load('/why/app/pages/bench/terminal.ts') as typeof import('../../app/pages/bench/terminal.ts');
  const {prompts} = await load('/why/app/pages/runtime/prompts.ts') as typeof import('../../app/pages/runtime/prompts.ts');
  const {free} = await load('/why/device/space.ts') as typeof import('../../device/space.ts');
  const {repoCard} = await load('/why/app/pages/remote/repo-card.ts') as typeof import('../../app/pages/remote/repo-card.ts');
  const {repoGear} = await load('/why/app/pages/remote/repo-gear.ts') as typeof import('../../app/pages/remote/repo-gear.ts');
  const {loadState} = await load('/why/home/state.ts') as typeof import('../../home/state.ts');
  const {core} = await load('/why/api/host.ts') as typeof import('../../api/host.ts');
  const {setEnvironment} = await load('/why/api/client.ts') as typeof import('../../api/client.ts');
  const connectLocal = async () => {
    setEnvironment({WHY_REMOTE:location.origin});
    await core('remote_connect',{url:location.origin});
    await loadState(['remote','sync']);
  };
  const {SETTLE} = await load('/why/app/pages/kit/common.ts') as typeof import('../../app/pages/kit/common.ts');
  const {executionRoot} = await load('/why/prompt/userland.ts') as typeof import('../../prompt/userland.ts');
  executionRoot.load = async () => ({profile:'canonical-aot-v1',generation:'test',index:{},executables:[],translator:null,muk:null,
    url:location.href} as unknown as Awaited<ReturnType<typeof executionRoot.load>>);
  executionRoot.executablesNow = () => [];
  const guests:Worker[]=[], inputs:string[][]=[], clipboard:string[]=[];
  Object.defineProperty(navigator, 'clipboard',{configurable:true,value:{writeText:async(s:string)=>{clipboard.push(s);}}});
  const Original=Worker;
  window.Worker=class extends Original {
    constructor(url:string|URL,options?:WorkerOptions) {
      if (!String(url).includes('/runtime/worker.ts')) {super(url,options);return;}
      super('/owner-guest.js',{type:'module'});
      guests.push(this); const input:string[]=[]; inputs.push(input);
      this.addEventListener('message',e=>{if(e.data.fixtureInput) input.push(e.data.fixtureInput);});
    }
  };
  await store.create('fixture','empty'); await store.put('fixture','kept.bin',new Uint8Array([6,2,1]));
  let running=0; document.body.append(prompts(n=>{running=n;}));
  const start=(role:'left'|'agent')=>{ const shell=role==='left'?term.sessionFor('fixture'):term.agentSessionFor('fixture'); shell.begin(); return shell; };
  const f={store,owner,term,free,repoGear,repoCard,connectLocal,settle:SETTLE,guests,inputs,clipboard,start,count:()=>running};
  window.ownerFixture=f;
  return f;
}
declare global { interface Window { ownerFixture: Awaited<ReturnType<typeof setup>> } }
test.beforeEach(async ({page}) => {
  await page.goto(origin+'/owner-fixture');
  await (await page.evaluateHandle(setup)).dispose();
});

test('an Agent alone appears in Runtime and the real storage core refuses maintenance',async ({page})=>{
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.count())).toBe(1);
  await expect(page.locator('[data-prompt-key="fixture:agent:stop"]')).toBeVisible();
  await page.evaluate(()=>{void window.ownerFixture.term.agentSessionFor('fixture').run('fixture-work');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.owner.promptHolds('fixture'))).toBe('busy');
  const result=await page.evaluate(async()=>{
    const {owner,free,store,term}=window.ownerFixture;
    const names=()=>owner.heldPromptRepos();
    const refuse=(p:Promise<unknown>)=>p.then(()=>'',(e:Error)=>e.message);
    const agent=term.agentSessionFor('fixture');
    const held={held:names(),human:!!owner.sessionIfAny('fixture'),same:agent===owner.sessionIfAny('fixture','agent'),
      kept:(await free(['repo:fixture'],names)).kept,rename:await refuse(store.renameRepo('fixture','renamed',names())),
      del:await refuse(store.deleteRepo('fixture',names())),bytes:[...await store.bytes('fixture','kept.bin')]};
    await owner.stopPrompt('fixture',true);
    return {...held,stopped:agent.ended&&!agent.running,after:names()};
  });
  expect(result).toMatchObject({held:['fixture'],human:false,same:true,kept:[['repo:fixture',expect.stringMatching(/Prompt/i)]],
    rename:expect.stringMatching(/Prompt/i),del:expect.stringMatching(/Prompt/i),bytes:[6,2,1],stopped:true,after:[]});
});

test('human and Agent keep separate input and clipboard permissions; stopping the repo stops both',async ({page})=>{
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.count())).toBe(1);
  await page.evaluate(()=>{window.ownerFixture.start('left');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.count())).toBe(2);
  await expect(page.locator('[data-prompt-key="fixture:left:stop"]')).toBeVisible();
  await expect(page.locator('[data-prompt-key="fixture:agent:stop"]')).toBeVisible();
  await page.evaluate(()=>{
    const {term,guests}=window.ownerFixture;
    term.agentSessionFor('fixture').typeIn('agent input'); term.sessionFor('fixture').typeIn('human input');
    guests[0].postMessage({type:'fixtureOutput',text:'\x1b]52;c;YWdlbnQ=\x07'});
    guests[1].postMessage({type:'fixtureOutput',text:'\x1b]52;c;aHVtYW4=\x07'});
  });
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.inputs)).toEqual([['agent input'],['human input']]);
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.clipboard)).toEqual(['human']);
  const after=await page.evaluate(async()=>{const {owner}=window.ownerFixture; const sessions=owner.allSessions().map(([,s])=>s);
    const before=owner.heldPromptRepos(); await owner.stopPrompt('fixture',true);
    return {before,ended:sessions.map(s=>s.ended),after:owner.heldPromptRepos(),remaining:owner.allSessions().length};});
  expect(after).toEqual({before:['fixture'],ended:[true,true],after:[],remaining:0});
});

test('a later owner is not stopped or deleted by an earlier local confirmation',async ({page})=>{
  await page.evaluate(()=>{const f=window.ownerFixture; f.start('left');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.sessionFor('fixture').running)).toBe(true);
  await page.evaluate(()=>{
    const {repoGear}=window.ownerFixture;
    const {gear,list}=repoGear({} as Context,'fixture',{why:async()=>null,free:async()=>{},freed:()=>{}});
    document.body.append(gear,list); gear.click();
  });
  await page.getByRole('menuitem',{name:'Delete',exact:true}).click();
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.agentSessionFor('fixture').running)).toBe(true);
  await page.evaluate(()=>new Promise<void>(resolve=>setTimeout(resolve,window.ownerFixture.settle)));
  await page.getByRole('button',{name:'Delete',exact:true}).click();
  await expect(page.getByRole('alert').filter({hasText:/Locked by an active Prompt/})).toBeVisible();
  const left=await page.evaluate(async()=>({owners:window.ownerFixture.count(),bytes:[...await window.ownerFixture.store.bytes('fixture','kept.bin')]}));
  expect(left).toEqual({owners:2,bytes:[6,2,1]});
});

for (const entry of ['gear delete','card discard'] as const) test(entry + ': a stale Remote confirmation never requests a passkey or removes a local copy',async ({page})=>{
  const requests:string[]=[];
  await page.route(url=>url.pathname.startsWith('/api/'),async route=>{
    const path=new URL(route.request().url()).pathname; requests.push(path);
    await route.fulfill({contentType:'application/json',body:JSON.stringify(path.endsWith('list-user-passkeys')?[]:path.endsWith('get-session')?{user:{id:'test-user'},session:{token:'test-session'}}:null)});
  });
  await page.evaluate(async entry=>{
    const {repoGear,repoCard,connectLocal}=window.ownerFixture;
    await connectLocal();
    if (entry === 'gear delete') {
      const {gear,list}=repoGear({} as Context,'fixture',{backedHere:true,why:async()=>null,free:async()=>{},freed:()=>{}});
      document.body.append(gear,list); gear.click();
    } else {
      const now=Date.now();
      document.body.append(repoCard('fixture',{bytes:3,modified:now},
        {name:'fixture',head:null,version:1,bytes:3,updatedAt:new Date(now).toISOString(),offAt:now,until:now+1},
        undefined,{forge(){},toPlan(){},makeServer(){},paint:async()=>{},ends:()=>({done:async()=>{},ended:async()=>{},keyed(){}})}));
    }
  },entry);
  const action=entry==='gear delete'?'Delete':'Delete permanently';
  await page.getByRole(entry==='gear delete'?'menuitem':'button',{name:action,exact:true}).click();
  await page.getByRole('textbox',{name:'Repo name'}).fill('fixture');
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.agentSessionFor('fixture').running)).toBe(true);
  await page.evaluate(()=>new Promise<void>(resolve=>setTimeout(resolve,window.ownerFixture.settle)));
  await page.getByRole('button',{name:action,exact:true}).click();
  await expect(page.getByRole('alert').filter({hasText:/Locked by an active Prompt/})).toBeVisible();
  expect(requests).toContain('/api/auth/passkey/list-user-passkeys');
  expect(requests.filter(p=>!p.endsWith('list-user-passkeys')&&!p.endsWith('get-session'))).toEqual([]);
  expect(await page.evaluate(async()=>[...await window.ownerFixture.store.bytes('fixture','kept.bin')])).toEqual([6,2,1]);
  expect(await page.evaluate(()=>window.ownerFixture.count())).toBe(1);
});

test('a signed-out repo keeps its sign-in reason; the active Agent holds only its otherwise-freeable resources',async ({page})=>{
  const result=await page.evaluate(async()=>{
    const {owner,store,start,free}=window.ownerFixture;
    const path='/why/device/space.ts';
    const {readSpace}=await import(path) as typeof import('../../device/space.ts');
    const bytes=new TextEncoder();
    await store.put('fixture','package.json',bytes.encode('{}'));
    await store.put('fixture','node_modules/pkg/index.js',bytes.encode('held bytes'));
    const held=()=>owner.heldPromptRepos();
    const rows=async()=>Object.fromEntries((await readSpace(held(),true)).items
      .filter(i=>i.id==='repo:fixture'||i.id==='derived:fixture').map(i=>[i.id,[i.room,i.why]]));
    const before=await rows();
    start('agent');
    const during=await rows();
    const refused=(await free(['derived:fixture'],held)).kept;
    await owner.stopPrompt('fixture',true);
    return {before,during,refused,after:await rows()};
  });
  const keep=['Keep','Sign in to Remote to delete'];
  expect(result.before).toMatchObject({'repo:fixture':keep,'derived:fixture':['Free',expect.any(String)]});
  expect(result.during).toEqual({'repo:fixture':keep,'derived:fixture':['Keep','Locked by an active Prompt']});
  expect(result.refused).toEqual([['derived:fixture','Locked by an active Prompt']]);
  expect(result.after).toEqual(result.before);
});
