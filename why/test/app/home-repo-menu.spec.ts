import {expect, test} from './fixtures.ts';

test.use({viewport: {width: 320, height: 568}, isMobile: true, hasTouch: true});

test('Home’s repo key opens and closes in place at the foot of a phone; only the name travels', async ({signedIn: app}) => {
  const {page} = app;
  const name = 'repo-actions';
  await app.newRepo.make(name);
  await app.rail.go('home');
  const row = app.main.getByRole('group', {name, exact: true});
  const more = row.getByRole('button', {name: `Actions for ${name}`});
  const menu = row.getByRole('menu', {name: `Actions for ${name}`});
  await expect(more).toBeVisible();
  const [body, key] = await Promise.all([row.locator('.card-open').boundingBox(), more.boundingBox()]);
  expect(key!.x).toBeGreaterThanOrEqual(body!.x + body!.width - 1);
  expect(key!.width).toBeGreaterThanOrEqual(24);
  // Put the key visibly at the foot, leaving no room below for its menu. Tap physical coordinates so the
  // test runner does not scroll the key into the middle of the view before pressing it.
  await more.evaluate(el => {
    const rect = el.getBoundingClientRect();
    scrollBy({top: rect.bottom - document.documentElement.clientHeight + 2, behavior: 'instant'});
  });
  const standing = () => more.evaluate(el => {
    const r = el.getBoundingClientRect();
    return {x: r.left + r.width / 2, y: r.top + r.height / 2, top: r.top, scroll: scrollY, history: history.length,
      width: innerWidth, height: innerHeight};
  });
  const at = await standing();
  expect(at.y).toBeGreaterThan(520);
  expect(at.y).toBeLessThan(568);
  await page.touchscreen.tap(at.x, at.y);
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await expect(menu.locator('.home-repo-menu-name')).toHaveText(name);
  await expect(menu.getByRole('menuitem', {name: /^(View on Remote|Rename…)$/})).toBeFocused();
  await expect(menu).toHaveCSS('background-color', 'rgb(26, 39, 45)');
  const remove = menu.getByRole('menuitem').last();
  await expect(remove).toHaveText('Delete repository…');
  await expect(remove).toHaveCSS('color', 'rgb(248, 123, 120)');
  await expect(menu.getByRole('separator')).toHaveCount(0);
  await expect(app.main).toHaveAttribute('data-place', 'home');
  expect(await standing()).toEqual(at);
  expect(await menu.evaluate(el => [...el.querySelectorAll('[role="menuitem"]')]
    .every(item => item.scrollWidth <= item.clientWidth))).toBe(true);
  const box = (await menu.boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThan(at.top);
  expect(box.x + box.width).toBeLessThanOrEqual(320);

  // The key still sits under the hand. Opening a second time and dismissing from the keyboard keeps its focus.
  await page.touchscreen.tap(at.x, at.y);
  await expect(menu).toBeHidden();
  await more.press('Enter');
  await expect(menu).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(more).toBeFocused();
  // A key's brief press feedback is not a jump of the document; compare its standing geometry.
  await expect.poll(standing).toEqual(at);
  await row.locator('.card-open').tap();
  await expect(app.main).toHaveAttribute('data-place', 'forge');
  await expect(app.forge.editor('README.md')).toBeVisible();
});
