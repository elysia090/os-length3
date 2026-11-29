import {expect, test} from './fixtures.ts';

test('an unresolved startup never paints the legacy rail, on first open or reload', async ({page}) => {
  const origin = process.env.SELFTEST_APP!;
  let resume: () => void = () => {};
  let held = new Promise<void>(resolve => { resume = resolve; });
  await page.route(/\/assets\/.*\.wasm(?:\?.*)?$/, async route => {
    await held;
    await route.continue();
  });
  const checkWaiting = async () => {
    // main has mounted the rail, but the core has not supplied state and the
    // actual desk hasn't been selected. Inspect that interval, not the settled page.
    const rail = page.locator('body > .rail');
    await expect(rail.locator('.rail-item').first()).toBeAttached();
    await expect(page.locator('#page')).not.toHaveAttribute('data-place', /.+/);
    await expect(rail).toBeHidden({timeout: 1500});
  };
  try {
    await page.goto(origin, {waitUntil: 'domcontentloaded'});
    await checkWaiting();
  } finally { resume(); }
  await expect(page.locator('#page')).toHaveAttribute('data-place', 'home');
  await expect(page.locator('#page .forge-places-key')).toBeVisible();

  await page.locator('#page .forge-places-key').click();
  await page.getByRole('menuitemradio', {name: 'Runtime', exact: true}).click();
  await expect(page.locator('#page')).toHaveAttribute('data-place', 'runtime');
  held = new Promise<void>(resolve => { resume = resolve; });
  try {
    await page.reload({waitUntil: 'domcontentloaded'});
    await checkWaiting();
  } finally { resume(); }
  await expect(page.locator('#page')).toHaveAttribute('data-place', 'runtime');
  await expect(page.locator('#page .forge-places-key')).toBeVisible();
});
