import {expect, test} from './fixtures.ts';
import type {App} from './app.ts';

// A window too narrow for two columns: the index folds into one line over the paper, what stood beside goes under, and
// nothing is ever wider than the window. What a finger presses is two cells high.

const PLACES = ['home', 'forge', 'git', 'server', 'inbox', 'runtime', 'remote'] as const;
const wider = (app: App) => app.page.evaluate(() => {
  const doc = document.documentElement;
  return doc.scrollWidth > innerWidth ? [...document.querySelectorAll<HTMLElement>('#page *')].filter((e) => e.getBoundingClientRect().right > innerWidth + 1 && e.checkVisibility()).map((e) => e.className).slice(0, 5) : [];
});

test('no place is ever wider than the window, however narrow, with the worst names in it', async ({signedIn: app}) => {
  test.setTimeout(60_000);
  const long = 'a-repo-with-a-name-nobody-would-want-to-write-twice';
  await app.newRepo.make(long);
  await app.forge.write('notes/Donaudampfschifffahrtsgesellschaftskapitaen-und-seine-Muetze.md', 'x '.repeat(400));
  await app.rail.go('home');
  await app.home.add('Fix: Rindfleischetikettierungsueberwachungsaufgabenuebertragungsgesetz');
  await app.git.write(long, 'Fix: Rindfleischetikettierungsueberwachungsaufgabenuebertragungsgesetz');
  for (const width of [320, 390, 600, 768, 900, 1099, 1180]) {
    await app.page.setViewportSize({width, height: width < 500 ? 640 : 820});
    for (const place of PLACES) {
      await app.page.evaluate((to) => { location.hash = `#/${to}`; }, place);
      await expect(app.main).toHaveAttribute('data-place', place);
      await app.settled();
      expect(await wider(app), `${place} at ${width}`).toEqual([]);
    }
  }
});

test.describe('on a phone', () => {
  test.use({viewport: {width: 390, height: 844}, hasTouch: true, isMobile: true});

  test('the index is one line over the paper; pressed it lies open, and one chosen folds it', async ({app}) => {
    await app.page.setViewportSize({width: 1280, height: 844});
    await app.newRepo.make('garden');
    await app.forge.write('gate.md', 'shut\n');
    await app.page.setViewportSize({width: 390, height: 844});
    const fold = app.main.locator('.index-fold:visible');
    await expect(app.forge.index).toBeHidden();
    await expect(fold).toHaveText(/gate\.md/);
    await fold.tap();
    await expect(fold).toHaveAttribute('aria-expanded', 'true');
    await app.forge.line('README.md').locator('.index-row').tap();
    await expect(app.forge.index).toBeHidden();
    await expect(app.forge.editor('README.md')).toBeVisible();
    await fold.tap();
    await app.page.keyboard.press('Escape');
    await expect(app.forge.index).toBeHidden();
    await expect(fold).toBeFocused();
  });

  test('what a finger presses is big enough, and held, a line brings out what can be done with it', async ({app}) => {
    await app.newRepo.make('garden');
    await app.rail.go('home');
    await app.home.add('Oil the gate');
    for (const place of ['home', 'forge', 'git', 'runtime'] as const) {
      await app.rail.go(place);
      const fold = app.main.locator('.index-fold:visible');
      if (await fold.count()) await fold.tap();
      const small = await app.main.locator('.place-tab:visible, .index-row:visible, .index-fold:visible').evaluateAll((all) => all
        .filter((e) => { const r = e.getBoundingClientRect(); return r.height < 44; }).map((e) => `${e.textContent} ${e.getBoundingClientRect().height}`));
      expect(small, place).toEqual([]);
    }
    await app.rail.go('home');
    const at = (await app.home.repo('garden').boundingBox())!;
    const cdp = await app.page.context().newCDPSession(app.page), point = {x: at.x + 20, y: at.y + at.height / 2};
    await cdp.send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [point]});
    await expect(app.home.slip).toBeVisible();
    await cdp.send('Input.dispatchTouchEvent', {type: 'touchEnd', touchPoints: []});
    await expect(app.home.slip, 'the finger lifted, it stays').toBeVisible();
    const slip = (await app.home.slip.boundingBox())!;
    expect(slip.x).toBeGreaterThanOrEqual(0);
    expect(slip.x + slip.width).toBeLessThanOrEqual(390);
  });

  test('a field written in does not make the phone zoom: its words are 16 px or more', async ({signedIn: app}) => {
    await app.newRepo.make('garden');
    for (const place of PLACES) {
      await app.page.evaluate((to) => { location.hash = `#/${to}`; }, place);
      await expect(app.main).toHaveAttribute('data-place', place);
      const small = await app.main.locator('input:visible, textarea:visible, [contenteditable]:visible').evaluateAll((all) => all.filter((e) => parseFloat(getComputedStyle(e).fontSize) < 16).map((e) => e.className));
      expect(small, place).toEqual([]);
    }
  });
});
