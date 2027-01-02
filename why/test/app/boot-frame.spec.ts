import type {Page} from '@playwright/test';
import {expect, test} from './fixtures.ts';

// Opened, the app shows the place it was left at and nothing before it: the bare desk, then that place whole.

const DESK = 'rgb(58, 61, 54)';

/** Every place painted from the page's first frame on, `left` the one this browser was left at. */
async function watch(page: Page, left: string) {
  await page.addInitScript((left) => {
    localStorage.setItem('why.os.purpose', left);
    const painted: string[] = [];
    Object.assign(window, {painted, steps: history.length});
    const look = () => {
      const at = document.getElementById('page'), tab = at?.querySelector('[data-to]');
      if (at?.dataset.place && tab?.getClientRects().length && getComputedStyle(tab).visibility === 'visible' && painted.at(-1) !== at.dataset.place) painted.push(at.dataset.place);
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  }, left);
}
const painted = (page: Page) => page.evaluate(() => (window as unknown as {painted: string[]}).painted);

/** What is asked for at `url` held until let go; `asked` once it has been. */
async function hold(page: Page, url: RegExp) {
  let free = () => {}, seen = () => {};
  const held = new Promise<void>((done) => { free = done; }), asked = new Promise<void>((done) => { seen = done; });
  await page.route(url, async (route) => { seen(); await held; await route.continue(); });
  return {asked, free: () => free()};
}

test('the first thing drawn is the place left, opened anew and read again', async ({page}) => {
  for (const place of ['home', 'forge', 'git', 'server', 'inbox', 'runtime']) {
    const tab = await page.context().newPage();
    await watch(tab, place);
    await tab.goto(process.env.SELFTEST_APP!, {waitUntil: 'domcontentloaded'});
    for (const again of [false, true]) {
      if (again) await tab.reload({waitUntil: 'domcontentloaded'});
      await expect.poll(() => painted(tab), place).toEqual([place]);
      await expect(tab.locator('body')).toHaveCSS('background-color', DESK);
    }
    await tab.close();
  }
});

test('until what it holds is read, only the desk shows', async ({page}) => {
  await watch(page, 'runtime');
  const core = await hold(page, /\/assets\/.*\.wasm(?:\?.*)?$/);
  await page.goto(process.env.SELFTEST_APP!, {waitUntil: 'domcontentloaded'});
  await core.asked;
  await page.waitForTimeout(300);
  expect(await painted(page)).toEqual([]);
  await expect(page.locator('body')).toHaveCSS('background-color', DESK);
  core.free();
  await expect.poll(() => painted(page)).toEqual(['runtime']);
});

test('an invitation opened goes to its server, and the place left is neither shown nor a step back', async ({page}) => {
  await watch(page, 'home');
  const server = await hold(page, /\/assets\/page-[^/]+\.js$/);
  await page.goto(`${process.env.SELFTEST_APP!}/#guest=012345abcdef.${'a'.repeat(32)}`, {waitUntil: 'domcontentloaded'});
  await server.asked;
  expect(await painted(page)).toEqual([]);
  server.free();
  await expect.poll(() => painted(page)).toEqual(['server']);
  expect(await page.evaluate(() => history.length - (window as unknown as {steps: number}).steps)).toBe(0);
});

test('signed in, what the Remote has comes before the place is here, and still nothing else shows', async ({signedIn: {page}}) => {
  await watch(page, 'runtime');
  const runtime = await hold(page, /\/assets\/runtime-[^/]+\.js$/);
  const synced = page.waitForResponse((r) => new URL(r.url()).pathname === '/v1/moved' && r.ok());
  await page.evaluate(() => history.replaceState(null, '', '/'));
  await page.reload({waitUntil: 'domcontentloaded'});
  await runtime.asked;
  await (await synced).finished();
  await page.waitForTimeout(500);
  expect(await painted(page)).toEqual([]);
  await expect(page.locator('#page')).toHaveAttribute('aria-busy', 'true');
  runtime.free();
  await expect.poll(() => painted(page)).toEqual(['runtime']);
  await expect(page.locator('#page')).not.toHaveAttribute('aria-busy', 'true');
});
