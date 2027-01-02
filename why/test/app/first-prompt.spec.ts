import {writeFileSync} from 'node:fs';
import {expect, test} from './fixtures.ts';
import {rootCommand} from './paths.ts';

// The first Prompt in a browser: what it fetches before its prompt line
// comes, and how long that takes, from a cold browser (nothing cached) and
// again after a reload (what it fetched before is the browser's). why is
// the whole root, but a Prompt reads only what its programs open, so the
// first prompt costs the index, the machine that runs it and the few files
// its shell reads, not the root. @slow, as the Prompt's other tests.

const MB = 1e6;
/** What a cold first Prompt may fetch at most, as it comes over the wire: the machine (4.7 MB, its kernel 3.2), what its
 * shell reads of the root (1.2 MB) and the root's index (0.2 MB, which is fetched when a repo is opened and not before). */
const BUDGET = 6.2 * MB;
/** What is brought once its shell waits, for the next visit to go on from: the machine saved after it has started. */
const SAVED = 9 * MB;

test.describe('the first Prompt', {tag: '@slow'}, () => {
  test.skip(!process.env.SELFTEST_SLOW, '@slow: SELFTEST_SLOW=1 runs it');
  test('downloads only the startup data and reuses it after a reload', async ({app}) => {
    test.setTimeout(300_000);
    type Response = {url: string; bytes: number};
    let recording: {got: Response[]; pending: Promise<void>[]} | undefined;
    // Every response the page and its workers take while the Prompt starts (a worker's synchronous reads too).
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
      const ahead = all.filter(g => saved.has(g.url)), waited = all.filter(g => !saved.has(g.url)), sum = (of: Response[]) => of.reduce((n, g) => n + g.bytes, 0);
      return {ms, bytes: sum(waited), ahead: sum(ahead), requests: waited.length, largest: [...waited].sort((a, b) => b.bytes - a.bytes).slice(0, 6)};
    };
    const saved = new Set(await app.page.evaluate(async () => {
      const r = await fetch('/webroot/warm.json');
      if (!r.ok) return [];
      const {state, code} = await r.json();
      return [state, code].map(({path}) => `/webroot/${path}`);
    }));
    // make already opens Forge and starts preparing the Prompt. Include that
    // work in cold, just as warm includes preparation triggered by reload.
    const cold = await first(async () => {
      await app.newRepo.make('hello');
      await app.newRepo.openInForge();
    }, false);
    const warm = await first(async () => { await app.page.reload(); await app.settled(); await app.rail.go('forge'); }, true);
    let started = Date.now();
    const cmd = rootCommand();
    const version = new RegExp(`^${cmd} \\d+\\.\\d+\\.\\d+`, 'm');
    await app.forge.run(`${cmd} --version`);
    await expect(app.forge.prompt).toContainText(version, {timeout: 120_000});
    const why = {ms: Date.now() - started};
    started = Date.now();
    await app.forge.run(`${cmd} --version`);
    await expect(app.forge.prompt).toContainText(version, {timeout: 120_000});
    const whyReady = {ms: Date.now() - started};
    const said = JSON.stringify({cold, warm, why, whyReady}, null, 2);
    console.log(`first Prompt: ${said}`);
    if (process.env.FIRST_PROMPT_OUT) writeFileSync(process.env.FIRST_PROMPT_OUT, said);
    expect(cold.bytes, said).toBeLessThan(BUDGET);
    expect(cold.ahead, said).toBeLessThan(SAVED);
    expect(warm.bytes + warm.ahead, said).toBeLessThan(cold.bytes);
  });
});
