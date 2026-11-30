const assert = require('node:assert/strict');
const {chromium} = require(process.env.PLAYWRIGHT);

async function measure() {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME,
    args: ['--disable-dev-shm-usage'],
    chromiumSandbox: process.env.CHROME_NO_SANDBOX !== '1',
  });
  try {
    const page = await browser.newPage();
    const requests = [];
    page.on('request', r => { if (r.url().startsWith('http')) requests.push(r.url()); });
    page.on('pageerror', e => console.error(e));
    await page.goto(process.env.URL);
    await page.waitForFunction(() => typeof globalThis.prepareExact === 'function');
    let prep, run, loaderToVerifiedObjectMs, navigationToVerifiedObjectMs;
    if (process.argv.includes('--cold')) {
      const before = requests.length;
      ({prep, run, loaderToVerifiedObjectMs, navigationToVerifiedObjectMs} =
        await page.evaluate(async () => {
          const start = performance.now();
          const prep = await globalThis.prepareExact();
          performance.clearResourceTimings();
          const run = await globalThis.runExact();
          const end = performance.now();
          assertLocalQuiet();
          return {prep, run, loaderToVerifiedObjectMs: end - start, navigationToVerifiedObjectMs: end};

          function assertLocalQuiet() {
            if (performance.getEntriesByType('resource').some(r => r.name.startsWith(location.origin + '/')))
              throw Error('a browser resource was requested after preparation');
          }
        }));
      assert.equal(requests.length - before, prep.stats.fetched, 'extra request during cold run');
    } else {
      prep = await page.evaluate(() => globalThis.prepareExact());
      const before = requests.length;
      run = await page.evaluate(() => globalThis.runExact());
      assert.equal(requests.length, before, 'unexpected request after preparation');
    }
    const negativePrep = await page.evaluate(() => globalThis.stageReject());
    const before = requests.length;
    const negative = await page.evaluate(() => globalThis.runExact(true));
    assert.equal(requests.length, before, 'unexpected request after negative preparation');
    console.log(JSON.stringify({
      chrome: browser.version(), prep, run, loaderToVerifiedObjectMs, navigationToVerifiedObjectMs,
      negativePrep, negative,
    }, null, 2));
  } finally {
    await browser.close();
  }
}

measure().catch(e => { console.error(e); process.exitCode = 1; });
