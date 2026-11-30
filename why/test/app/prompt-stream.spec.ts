import {expect, test} from './fixtures.ts';

test.use({storageState: async ({helloC}, use) => { await use(helloC); }});

test('real Prompt receives an OSC even when the introducer spans guest output deliveries', {tag: '@slow'}, async ({app}) => {
  test.skip(!process.env.SELFTEST_SLOW, 'needs a staged browser distribution');
  test.setTimeout(150_000);
  await app.newRepo.openInForge();
  await app.forge.startPrompt('hello');
  const page = app.page;
  // This isolated page captures writes to its clipboard capability, never the host clipboard.
  await page.evaluate(() => {
    const writes: string[] = [];
    Object.assign(globalThis, {promptClipboardWrites: writes});
    Object.defineProperty(navigator, 'clipboard', {configurable: true, value: {writeText: async (s: string) => { writes.push(s); }}});
  });
  // Sleep longer than the output gathering period between ESC, ], and ST.
  await app.forge.run("printf '\\033'; sleep 0.25; printf ']52;c;c3BsaXQ=\\033'; sleep 0.25; printf '\\\\STREAM_OK\\n'");
  await expect(app.forge.prompt.locator('.term-out')).toContainText(/^STREAM_OK$/m, {timeout: 40_000});
  await expect.poll(() => page.evaluate(() => (globalThis as typeof globalThis & {promptClipboardWrites: string[]}).promptClipboardWrites)).toEqual(['split']);
});
