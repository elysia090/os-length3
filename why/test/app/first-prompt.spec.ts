import {writeFileSync} from 'node:fs';
import {expect, test} from './fixtures.ts';
import {rootCommand, stagedRootIndex} from './paths.ts';
import {aotObjects} from '../../../ricebox/distribution/format/aot-frames.ts';

// The first Prompt in a browser: what it fetches before its prompt line
// comes, and how long that takes, from a cold browser (nothing cached) and
// again after a reload (what it fetched before is the browser's). why is
// the whole root, but a Prompt reads only what its programs open, so the
// first prompt costs the index, the translator, its shell's (bash's) and
// BusyBox's translations and the few files they read, not the root. @slow,
// as the Prompt's other tests.

const MB = 1e6;
/** What a cold first Prompt may fetch at most: the index, the translator, bash and BusyBox with their translations (3.1
 * and 1.6 MB), the files they read. */
const BUDGET = 6 * MB;

test.describe('the first Prompt', {tag: '@slow'}, () => {
  test.skip(!process.env.SELFTEST_SLOW, '@slow: SELFTEST_SLOW=1 runs it');
  // The earlier pin may warm Why in the background. The published root resolves it on demand.
  test.use({whyAhead: true});

  test('downloads only the startup data and reuses it after a reload', async ({app}) => {
    test.setTimeout(300_000);
    type Response = {url: string; bytes: number};
    let recording: {got: Response[]; pending: Promise<void>[]} | undefined;
    // Every response the page and its workers take while the Prompt starts (a worker's synchronous reads too).
    // What comes once its prompt line is there (why's translation, a few seconds after, for the Prompts after it) is not the first Prompt's.
    app.page.context().on('requestfinished', (r) => {
      const sample = recording;
      if (!sample || !/\/(webroot|userland|root)\//.test(r.url())) return;
      // Keep accepted observations with their own run, even when sizes resolves
      // after the prompt appears or a later run starts.
      sample.pending.push(r.sizes().then((s) => {
        sample.got.push({url: new URL(r.url()).pathname, bytes: s.responseBodySize + s.responseHeadersSize});
      }).catch(() => {}));
    });
    // From opening the repo (Forge reads why ahead as it shows it) to the Prompt's first prompt line, once written to.
    const first = async (open: () => Promise<unknown>, reloads: boolean) => {
      const sample = {got: [] as Response[], pending: [] as Promise<void>[]};
      recording = sample;
      const since = reloads ? 0 : await app.page.evaluate(() => performance.now());
      const started = Date.now();
      await open();
      await app.forge.startPrompt('hello');
      const ms = Date.now() - started;
      recording = undefined;
      // What the page itself fetched, as its own clock has it (bytes over the wire: none for what it had); the Worker's reads into the packs, as heard above.
      const page = await app.page.evaluate((t) => (performance.getEntriesByType('resource') as PerformanceResourceTiming[])
        .filter((e) => e.startTime >= t && /\/(webroot|userland|root)\//.test(e.name)).map((e) => ({url: new URL(e.name).pathname, bytes: e.transferSize})), since);
      await Promise.all(sample.pending);
      const all = [...page, ...sample.got.filter((g) => g.url.includes('/packs/'))];
      return {ms, bytes: all.reduce((n, g) => n + g.bytes, 0), requests: all.length, largest: [...all].sort((a, b) => b.bytes - a.bytes).slice(0, 6)};
    };
    // make already opens Forge and starts preparing the Prompt. Include that
    // work in cold, just as warm includes preparation triggered by reload.
    const cold = await first(async () => {
      await app.newRepo.make('hello');
      await app.newRepo.openInForge();
    }, false);
    const warm = await first(async () => { await app.page.reload(); await app.settled(); await app.rail.go('forge'); }, true);
    let started = Date.now();
    const cmd = rootCommand(), published = stagedRootIndex()?.execution;
    const version = new RegExp(`^${cmd} \\d+\\.\\d+\\.\\d+`, 'm');
    let aotRequests = 0;
    if (published) {
      const program = published.programs.find(value => value.path === '/usr/bin/' + cmd);
      expect(program, 'the published root has the indexed Why CLI').toBeDefined();
      const urls = new Set(aotObjects(program!.wasm).map(asset => '/webroot/' + asset.path));
      app.page.context().on('request', request => { if (urls.has(new URL(request.url()).pathname)) aotRequests++; });
    }
    await app.forge.run(`${cmd} --version`);
    await expect(app.forge.prompt).toContainText(version, {timeout: 120_000});
    const why = {ms: Date.now() - started};
    if (published) {
      expect(aotRequests).toBeGreaterThan(0);
      await expect(app.page.locator('.term[data-ahead]')).toHaveCount(0);
    } else {
      await expect(app.page.locator('.term[data-ahead]')).toHaveAttribute('data-ahead', new RegExp(`/usr/bin/${cmd}`), {timeout: 120_000});
    }
    const afterFirst = aotRequests;
    started = Date.now();
    await app.forge.run(`${cmd} --version`);
    await expect(app.forge.prompt).toContainText(version, {timeout: 120_000});
    if (published) expect(aotRequests).toBe(afterFirst);
    const whyReady = {ms: Date.now() - started};
    const said = JSON.stringify({cold, warm, why, whyReady}, null, 2);
    console.log(`first Prompt: ${said}`);
    if (process.env.FIRST_PROMPT_OUT) writeFileSync(process.env.FIRST_PROMPT_OUT, said);
    expect(cold.bytes, said).toBeLessThan(BUDGET);
    expect(warm.bytes, said).toBeLessThan(cold.bytes);
  });
});
