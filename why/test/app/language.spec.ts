import {expect, test} from './fixtures.ts';

// The language is chosen in one's own menu; everything speaks it at once, and the next time.

test('choosing 日本語 shows the page in Japanese, and it stays chosen', async ({app}) => {
  await app.me.language('日本語');
  const speaks = async () => {
    await expect(app.page.locator('html')).toHaveAttribute('lang', 'ja');
    await expect(app.main.getByRole('region', {name: '今日'})).toBeVisible();
  };
  await speaks();
  await app.open();
  await speaks();
  await app.me.language('English');
  await expect(app.main.getByRole('region', {name: 'Today'})).toBeVisible();
});

test('in Japanese no place keeps a sentence in English', async ({signedIn: app}) => {
  test.setTimeout(60_000);
  await app.newRepo.make('hello');
  await app.me.language('日本語');
  const places: [string, string[]][] = [['home', []], ['forge', []], ['git', []], ['server', []], ['inbox', []],
    ['runtime', ['storage', 'environments', 'dotfiles', 'agent']], ['remote', ['repos', 'sign-in', 'devices', 'plan']]];
  for (const [place, parts] of places) for (const part of parts.length ? parts : ['']) {
    await app.page.evaluate((to) => { location.hash = `#/${to}`; }, [place, part].filter(Boolean).join('/'));
    await expect(app.main).toHaveAttribute('data-place', place);
    await app.page.waitForTimeout(400);
    // Three words of Latin letters in a row, each in small letters, are a sentence nobody translated.
    const text = (await app.main.innerText()).split('\n').filter((l) => /(?:^|\s)[a-z]{2,}(?:\s+[a-z]{2,}){2,}/.test(l));
    expect(text, `${place} ${part}`).toEqual([]);
  }
});
