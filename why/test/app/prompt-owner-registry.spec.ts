import {expect, test} from '@playwright/test';
import {openPromptFixture, promptFixtureServer} from './support/prompt-session.ts';

let fixture: Awaited<ReturnType<typeof promptFixtureServer>>;
test.beforeAll(async()=>{fixture=await promptFixtureServer();});
test.afterAll(async()=>{await fixture?.server.close();});
test.beforeEach(async({page})=>{await openPromptFixture(page,fixture.origin);});

test('an Agent alone appears in Runtime and the real storage core refuses maintenance',async ({page})=>{
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.count())).toBe(1);
  await expect(page.locator('[data-run="fixture:agent"]')).toBeVisible();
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
  await expect(page.locator('[data-run="fixture:left"]')).toBeVisible();
  await expect(page.locator('[data-run="fixture:agent"]')).toBeVisible();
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
  await page.evaluate(()=>window.ownerFixture.row());
  await page.locator('[data-item="fixture"]').getByRole('button',{name:'Actions for fixture'}).click();
  await page.getByRole('menuitem',{name:'Delete',exact:true}).click();
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.agentSessionFor('fixture').running)).toBe(true);
  await page.getByRole('button',{name:'Delete',exact:true}).click();
  await expect(page.getByRole('alert').filter({hasText:/Locked by an active Prompt/})).toBeVisible();
  const left=await page.evaluate(async()=>({owners:window.ownerFixture.count(),bytes:[...await window.ownerFixture.store.bytes('fixture','kept.bin')]}));
  expect(left).toEqual({owners:2,bytes:[6,2,1]});
});

test('a stale Remote confirmation never requests a passkey or removes a local copy',async ({page})=>{
  const requests:string[]=[];
  await page.route(url=>url.pathname.startsWith('/api/'),async route=>{
    const path=new URL(route.request().url()).pathname; requests.push(path);
    await route.fulfill({contentType:'application/json',body:JSON.stringify(path.endsWith('list-user-passkeys')?[]:path.endsWith('get-session')?{user:{id:'test-user'},session:{token:'test-session'}}:null)});
  });
  await page.route('**/v1/moved',route=>route.fulfill({contentType:'application/json',body:JSON.stringify({repos:'one',home:{}})}));
  await page.route('**/v1/repos',route=>route.fulfill({contentType:'application/json',body:JSON.stringify([{name:'fixture',head:null,version:1,bytes:3,updatedAt:new Date().toISOString(),offAt:null}])}));
  await page.evaluate(async()=>{await window.ownerFixture.connectLocal();await window.ownerFixture.look();window.ownerFixture.row({remote:true});});
  await page.locator('[data-item="fixture"]').getByRole('button',{name:'Actions for fixture'}).click();
  await page.getByRole('menuitem',{name:'Delete',exact:true}).click();
  await page.getByRole('textbox',{name:'Repo name'}).fill('fixture');
  await page.evaluate(()=>{window.ownerFixture.start('agent');});
  await expect.poll(()=>page.evaluate(()=>window.ownerFixture.term.agentSessionFor('fixture').running)).toBe(true);
  await page.getByRole('button',{name:'Delete',exact:true}).click();
  await expect(page.getByRole('alert').filter({hasText:/Locked by an active Prompt/})).toBeVisible();
  expect(requests.filter(p=>!p.endsWith('list-user-passkeys')&&!p.endsWith('get-session'))).toEqual([]);
  expect(await page.evaluate(async()=>[...await window.ownerFixture.store.bytes('fixture','kept.bin')])).toEqual([6,2,1]);
  expect(await page.evaluate(()=>window.ownerFixture.count())).toBe(1);
});

test('a repo that is nowhere else is kept, Prompt or none; the active Agent holds only its otherwise-freeable resources',async ({page})=>{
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
  const keep=['Keep','Only on this device'];
  expect(result.before).toMatchObject({'repo:fixture':keep,'derived:fixture':['Free',expect.any(String)]});
  expect(result.during).toEqual({'repo:fixture':keep,'derived:fixture':['Keep','Locked by an active Prompt']});
  expect(result.refused).toEqual([['derived:fixture','Locked by an active Prompt']]);
  expect(result.after).toEqual(result.before);
});
