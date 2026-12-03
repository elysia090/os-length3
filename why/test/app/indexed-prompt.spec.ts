import {publishedWorkerPath} from '../../../ricebox/distribution/format/worker-route.ts';
import {expect, test} from './fixtures.ts';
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
});
