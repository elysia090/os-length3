import {publishedWorkerPath} from '../../../ricebox/distribution/format/worker-route.ts';
import {expect, test} from './fixtures.ts';
import {legacyHomeState, seedLegacyHome} from './fixtures/legacy-home.ts';
import {BROWSER_PROFILE} from './paths.ts';

if (BROWSER_PROFILE.kind !== 'indexed') throw new Error('Indexed Prompt needs the staged and pinned indexed root');

test.describe('indexed WHY', () => {
  test('the common Worker starts Bash over the repo the browser kept', async ({app}) => {
    test.setTimeout(300_000);
    const workerURL = new URL('/' + publishedWorkerPath, app.page.url()).href;
    const workers = new Set<string>();
    app.page.on('worker', worker => { workers.add(worker.url()); });

    await app.newRepo.make('indexed-gate');
    await app.newRepo.openInForge();
    await app.forge.editFile('README.md', 'saved by the browser Core\n');
    await app.page.reload();
    await app.settled();
    await app.rail.go('forge');
    await expect(app.forge.editor('README.md')).toHaveValue('saved by the browser Core\n');
    await app.forge.startPrompt('indexed-gate');
    await expect.poll(() => workers.has(workerURL), {timeout: 15_000}).toBe(true);
    await app.forge.run('printf \'Bash=%s\\n%s\\n\' "$BASH_VERSION" "$(<README.md)"');
    const output = app.forge.prompt.locator('.term-out');
    await expect(output).toContainText(/^Bash=\d+\.\d+\.\d+\(\d+\)-release$/m, {timeout: 40_000});
    await expect(output).toContainText(/^saved by the browser Core$/m);
  });

  test('the migrated Home repo reaches indexed Bash in the same browser', async ({app}) => {
    test.setTimeout(300_000);
    const repo = 'indexed-legacy', kept = 'stored in the legacy volume';
    await test.step('leave the repo only in the legacy volume', async () => {
      await app.newRepo.make(repo);
      await app.newRepo.openInForge();
      await app.forge.editFile('README.md', kept + '\n');
      await seedLegacyHome(app.page);
      expect(await legacyHomeState(app.page)).toMatchObject({
        kept: ['root3-core'], before: expect.arrayContaining(['root3.os.repo']), repo: null,
      });
    });
    await test.step('migrate and reopen from Home in the same browser context', async () => {
      // Same origin and context, with no current volume: only the real migration can recover the file.
      await app.open();
      await expect.poll(() => legacyHomeState(app.page)).toEqual({kept: ['why-core'], before: [], repo});
      await app.forge.open(repo);
      await expect(app.forge.editor('README.md')).toHaveValue(kept + '\n');
    });
    await test.step('read the migrated text in real indexed Bash', async () => {
      const workerURL = new URL('/' + publishedWorkerPath, app.page.url()).href;
      const worker = app.page.waitForEvent('worker', {predicate: w => w.url() === workerURL, timeout: 240_000});
      await Promise.all([app.forge.startPrompt(repo), worker]);
      await app.forge.run(`printf 'Bash=%s\\n%s\\n' "$BASH_VERSION" "$(<README.md)"`);
      const output = app.forge.prompt.locator('.term-out');
      await expect(output).toContainText(/^Bash=\d+\.\d+\.\d+\(\d+\)-release$/m, {timeout: 40_000});
      await expect(output).toContainText(/^stored in the legacy volume$/m);
    });
    await test.step('exit the same shell and retain its real status', async () => {
      // The successful exit hides the input, so do not use run(), which waits on that input.
      await app.forge.promptBox.fill('exit 37');
      await app.forge.promptBox.press('Enter');
      await expect(app.forge.prompt.getByText('Exited with code 37', {exact: true})).toBeVisible();
      await expect(app.forge.promptBox).toBeHidden();
    });
  });
});
