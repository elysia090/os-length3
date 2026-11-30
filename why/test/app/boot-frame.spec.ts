import type {Page} from '@playwright/test';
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
    await expect(page.locator('body')).toHaveCSS('background-color', 'rgb(58, 61, 54)');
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

async function watchPaints(page: Page, restore: string) {
  await page.addInitScript(place => {
    localStorage.setItem('why.os.purpose', place);
    const painted: string[] = [];
    Object.assign(window, {bootPaint: {painted, historyLength: history.length}});
    const record = (frame: string) => { if (painted.at(-1) !== frame) painted.push(frame); };
    const visible = (el: Element | null) => !!el?.getClientRects().length && getComputedStyle(el).visibility === 'visible';
    function capture() {
      const desk = document.getElementById('page');
      if (visible(document.querySelector('body > .rail .rail-item'))) record('legacy rail');
      if (desk?.dataset.place && visible(desk)) record(desk.dataset.place);
      requestAnimationFrame(capture);
    }
    requestAnimationFrame(capture);
  }, restore);
}

const bootPaint = (page: Page) => page.evaluate(() =>
  (window as unknown as {bootPaint: {painted: string[]; historyLength: number}}).bootPaint);

for (const place of ['home', 'forge', 'git', 'server', 'inbox', 'runtime']) {
  test(`first visible frame belongs to the restored ${place} desk`, async ({page}) => {
    await watchPaints(page, place);
    for (const reload of [false, true]) {
      if (reload) await page.reload({waitUntil: 'domcontentloaded'});
      else await page.goto(process.env.SELFTEST_APP!, {waitUntil: 'domcontentloaded'});
      await expect(page.locator('#page')).toHaveAttribute('data-place', place);
      await expect(page.locator('#page .forge-places-key')).toBeVisible();
      await expect(page.locator('body')).toHaveCSS('background-color', 'rgb(58, 61, 54)');
      await expect.poll(async () => (await bootPaint(page)).painted).toEqual([place]);
    }
  });
}

test('a startup invitation does not paint or put the saved desk in history before Server', async ({page}) => {
  await watchPaints(page, 'home');
  let unhold = () => {};
  let arrived = () => {};
  const hold = new Promise<void>(resolve => { unhold = resolve; });
  const serverAsked = new Promise<void>(resolve => { arrived = resolve; });
  await page.route(/\/assets\/page-[^/]+\.js$/, async route => {
    arrived();
    await hold;
    await route.continue();
  });
  try {
    await page.goto(`${process.env.SELFTEST_APP!}/#guest=012345abcdef.${'a'.repeat(32)}`, {waitUntil: 'domcontentloaded'});
    await serverAsked;
    // While Server's code is in flight, the previously open desk must not be drawn.
    await expect(page.locator('#page')).not.toHaveAttribute('data-place', /.+/, {timeout: 1000});
    expect((await bootPaint(page)).painted).toEqual([]);
  } finally { unhold(); }
  await expect(page.locator('#page')).toHaveAttribute('data-place', 'server');
  await expect.poll(async () => (await bootPaint(page)).painted).toEqual(['server']);
  expect(await page.evaluate(() => history.length)).toBe((await bootPaint(page)).historyLength);
});

test('signed-in startup does not paint Home when sync beats the restored desk', async ({signedIn: app}) => {
  const {page} = app;
  await watchPaints(page, 'runtime');
  let unhold = () => {};
  let held = () => {};
  const hold = new Promise<void>(resolve => { unhold = resolve; });
  const deskAsked = new Promise<void>(resolve => { held = resolve; });
  await page.route(/\/assets\/runtime-[^/]+\.js$/, async route => {
    held();
    await hold;
    await route.continue();
  });
  const synced = page.waitForResponse(r => new URL(r.url()).pathname === '/v1/moved' && r.ok());
  try {
    await page.reload({waitUntil: 'domcontentloaded'});
    await deskAsked;
    await (await synced).finished();
    // Keep the chunk held through the sync response and multiple paint opportunities.
    await page.waitForTimeout(800);
    expect((await bootPaint(page)).painted).toEqual([]);
    await expect(page.locator('#page')).not.toHaveAttribute('data-place', /.+/);
    await expect(page.locator('#page')).toHaveAttribute('aria-busy', 'true');
  } finally { unhold(); }
  await expect(page.locator('#page')).toHaveAttribute('data-place', 'runtime');
  await expect(page.locator('#page')).not.toHaveAttribute('aria-busy', 'true');
  await expect.poll(async () => (await bootPaint(page)).painted).toEqual(['runtime']);
});
