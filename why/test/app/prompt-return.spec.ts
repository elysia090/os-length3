import {expect,test} from './fixtures.ts';
test.use({storageState:async({helloC},use)=>{await use(helloC);}});
test('the same visible Prompt/Back key remains hit-testable when the underlying sheet parks',async({page,app})=>{
  await app.newRepo.openInForge(); await app.forge.use('Prompt');
  const back=page.getByRole('button',{name:'Back',exact:true}).and(page.locator('.forge-prompt-approach'));
  await expect(page.locator('.desk[data-prompt-parked]')).toHaveCSS('visibility','hidden');
  await expect(back).toBeVisible();
  await expect.poll(()=>back.evaluate(el=>{
    const r=el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));
  }),{timeout:4000}).toBe(true);
  await back.click({timeout:4000});
  await expect(app.forge.promptBox).toBeHidden();
  await expect(app.forge.editor('README.md')).toBeVisible();
});
