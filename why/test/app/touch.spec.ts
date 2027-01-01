import {expect, test} from './fixtures.ts';
import type {App} from './app.ts';

// What answers the hand: at once, in its own place, and the same everywhere. A press goes down where it is and is done
// when it is let go; the keyboard does all a pointer does; nothing written is lost by going away.

test('a press shows as it goes down, moves nothing around it, and let go elsewhere does nothing', async ({app}) => {
  await app.newRepo.make('garden');
  await app.rail.go('home');
  const tab = app.rail.button('git'), at = (await tab.boundingBox())!;
  await app.page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await app.page.mouse.down();
  await expect(tab).toHaveAttribute('data-down', /.*/);
  await expect(app.main).toHaveAttribute('data-place', 'home');
  await app.page.mouse.move(at.x + at.width / 2, at.y + 400, {steps: 3});
  await app.page.mouse.up();
  await expect(app.main).toHaveAttribute('data-place', 'home');
  await expect(tab).not.toHaveAttribute('data-down', /.*/);
  await tab.click();
  await expect(app.main).toHaveAttribute('data-place', 'git');
});

test('a place pressed is whole in the next frames: nothing slides, fades or grows', async ({app}) => {
  await app.newRepo.make('garden');
  for (const place of ['home', 'forge', 'git', 'runtime'] as const) await app.rail.go(place);
  const sheet = app.main.locator('.file-sheet:visible, .home-page:visible').first();
  await app.rail.button('git').click();
  const frames = await app.page.evaluate(() => new Promise<string[]>((done) => {
    const out: string[] = [];
    const look = () => {
      const s = [...document.querySelectorAll<HTMLElement>('.file-sheet')].find((e) => e.checkVisibility())!, r = s.getBoundingClientRect(), c = getComputedStyle(s);
      out.push([r.x, r.y, r.width, c.opacity, c.transform].join(' '));
      if (out.length < 12) requestAnimationFrame(look); else done(out);
    };
    requestAnimationFrame(look);
  }));
  expect(new Set(frames).size, frames.join('\n')).toBe(1);
  await expect(sheet).toBeVisible();
});

test('every place is gone to, worked and left by the keyboard alone, and what is on is always to be seen', async ({app}) => {
  await app.newRepo.make('garden');
  await app.rail.go('home');
  for (let i = 0, last = ''; i < 30; i++) {
    await app.page.keyboard.press('Tab');
    const on = await app.page.evaluate(() => {
      const e = document.activeElement as HTMLElement, r = e.getBoundingClientRect(), c = getComputedStyle(e);
      return e === document.body ? null : {what: (e.getAttribute('aria-label') ?? e.textContent ?? e.className).trim().slice(0, 40), seen: r.width > 0 && e.checkVisibility({opacityProperty: true}), ring: c.outlineStyle !== 'none' || !!e.closest('input, textarea, [contenteditable]') || c.textDecorationLine !== 'none' || c.boxShadow !== 'none' || c.backgroundColor !== 'rgba(0, 0, 0, 0)'
        || [...e.children].some((x) => getComputedStyle(x).textDecorationLine !== 'none') || getComputedStyle(e, '::before').backgroundColor !== 'rgba(0, 0, 0, 0)'};
    });
    if (!on || on.what === last) continue;
    last = on.what;
    expect(on.seen, `${on.what} has the keyboard and is not on the page`).toBe(true);
    expect(on.ring, `${on.what} has the keyboard and does not show it`).toBe(true);
  }
});

test('a letter typed is there in the next frame, and there still when one comes back', async ({signedIn: app}) => {
  await app.newRepo.make('garden');
  await app.server.make('Trip');
  for (const [place, field] of [['forge', (a: App) => a.forge.editor('README.md')], ['server', (a: App) => a.server.write]] as const) {
    await app.rail.go(place);
    await field(app).click();
    await app.page.keyboard.press('End');
    await field(app).evaluate((e: HTMLTextAreaElement) => {
      const w = window as unknown as {late: Promise<number>};
      w.late = new Promise((done) => e.addEventListener('keydown', () => {
        const had = e.value;
        let n = 0;
        const look = () => { if (e.value !== had || ++n > 10) done(n); else requestAnimationFrame(look); };
        requestAnimationFrame(look);
      }, {once: true}));
    });
    await app.page.keyboard.type('q');
    expect(await app.page.evaluate(() => (window as unknown as {late: Promise<number>}).late)).toBeLessThanOrEqual(2);
    await app.page.keyboard.type(' and more');
    await app.rail.go('home');
    await app.page.goBack();
    await expect(field(app)).toHaveValue(/q and more/);
  }
});

test('Back goes to the thing before, Forward to the one after, and never out of the app', async ({app}) => {
  await app.newRepo.make('garden');
  await app.forge.write('a.md', 'a\n');
  await app.forge.show('README.md');
  await app.rail.go('runtime');
  await app.runtime.open('Dotfiles');
  await app.page.goBack();
  await expect(app.runtime.part('Storage')).toHaveAttribute('aria-current', 'true');
  await app.page.goBack();
  await expect(app.forge.editor('README.md')).toBeVisible();
  await app.page.goBack();
  await expect(app.forge.editor('a.md')).toBeVisible();
  await app.page.goForward();
  await expect(app.forge.editor('README.md')).toBeVisible();
  // Twice at once, the second before the place come to is ready, is two steps too.
  await app.rail.go('runtime');
  await app.page.evaluate(async () => {
    history.back();
    await new Promise((went) => { addEventListener('popstate', went, {once: true}); });
    history.back();
  });
  await expect(app.forge.editor('a.md')).toBeVisible();
  // An address kept among one's own links opens where it was.
  await app.page.goto('about:blank');
  await app.page.goto('/#/forge/garden/a.md');
  await app.settled();
  await expect(app.forge.editor('a.md')).toBeVisible();
});

test('a press doubled by a shaky hand does not answer what it only just asked', async ({app}) => {
  await app.newRepo.make('garden');
  await app.rail.go('home');
  await app.home.of(app.home.repo('garden'));
  await app.home.line('Delete').dblclick();
  await expect(app.home.slip).toContainText('There is no other copy.');
  const sure = app.home.slip.getByRole('button', {name: 'Delete', exact: true}), at = (await sure.boundingBox())!;
  await app.page.mouse.dblclick(at.x + 8, at.y + 8);
  await expect(app.home.repo('garden')).toHaveCount(0);
});

test('pressed again and again, faster than a press that is taken for a doubled one, it answers', async ({app}) => {
  await app.newRepo.make('garden');
  await app.rail.go('home');
  await app.home.of(app.home.repo('garden'));
  await app.home.line('Delete').click();
  const sure = app.home.slip.getByRole('button', {name: 'Delete', exact: true}), at = (await sure.boundingBox())!;
  // On the slip, right over the key: the next press is the second of a double one, and those after it are not.
  await app.page.mouse.click(at.x + 8, at.y - 6);
  for (let i = 0; i < 4 && await sure.isVisible(); i++) {
    await app.page.mouse.click(at.x + 8, at.y + 8);
    await app.page.waitForTimeout(300);
  }
  await expect(app.home.repo('garden')).toHaveCount(0);
});

test('Escape puts away what is out, one thing at a time, and the keyboard is where it was', async ({app}) => {
  await app.newRepo.make('garden');
  await app.rail.go('home');
  const key = app.home.repo('garden');
  await key.focus();
  await app.page.keyboard.press('Shift+F10');
  await expect(app.home.slip).toBeVisible();
  await app.home.line('Delete').click();
  await expect(app.home.slip).toContainText('There is no other copy.');
  await app.page.keyboard.press('Escape');
  await app.page.keyboard.press('Escape');
  await expect(app.home.slip).toBeHidden();
  await expect(key).toBeFocused();
});

test('with less motion asked for, nothing on the page is on its way anywhere', async ({app}) => {
  await app.page.emulateMedia({reducedMotion: 'reduce'});
  await app.newRepo.make('garden');
  for (const place of ['home', 'forge', 'git', 'runtime'] as const) {
    await app.rail.button(place).click();
    expect(await app.page.evaluate(() => document.getAnimations().filter((a) => a.playState === 'running' && (a.effect?.getComputedTiming().duration as number) > 1).length), place).toBe(0);
  }
});
