// Run the CLI-staged Starter in real Chromium, not an alternate Worker or a
// fake guest. All assets and failure variants are served only on loopback.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {createReadStream, readFileSync, statSync} from 'node:fs';
import {createServer} from 'node:http';
import {extname, resolve, sep} from 'node:path';
import test from 'node:test';
import {chromium, expect} from '@playwright/test';
import {publishedWorkerPath} from '../../format/worker-route.ts';
import {systemManifestPath} from '../../format/system-prompt-route.ts';

type Trial = 'valid' | 'old' | 'manifest' | 'kernel' | 'retire';
const trials = new Set<Trial>(['valid', 'old', 'manifest', 'kernel', 'retire']);
const types: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json',
};
const forbidden = /(?:^|\/)(?:muk\.json|webroot\.json|root\.js|guest-worker\.js|tslinux|published-activation\.js)(?:$|\/)/;

test('the staged Starter consumes a genuine system Sods terminal and one guest wait result',
  {timeout: 1_050_000}, async () => {
    const staged = process.env.RICEBOX_SYSTEM_STARTER_SITE, executablePath = process.env.RICEBOX_STARTER_CHROME;
    assert(staged && executablePath, 'Supply the CLI-staged system site and stock Chromium');
    const directory = resolve(staged);
    const plan = JSON.parse(readFileSync(resolve(directory, 'ricebox-starter.json'), 'utf8'));
    assert.equal(plan.v, 4);
    const requests: {trial: Trial; path: string}[] = [];
    const host = createServer(async (req, res) => {
      const [prefix, trialName, ...parts] = new URL(req.url ?? '', 'http://localhost').pathname.slice(1).split('/');
      const trial = trialName as Trial;
      const path = parts.join('/') || 'index.html';
      if (prefix !== 'site' || !trials.has(trial) || req.method !== 'GET') {res.writeHead(404).end();return;}
      requests.push({trial, path});
      res.setHeader('Content-Security-Policy',
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; object-src 'none'; base-uri 'none'");
      if (forbidden.test(path)) {res.writeHead(404).end();return;}
      if (trial === 'retire' && path === systemManifestPath) return;
      if (trial === 'old' && path === 'ricebox-starter.json') {
        const fake = JSON.stringify({v: 1, generation: plan.releaseSha256, makerSha256: plan.releaseSha256,
          program: '/bin/sh', terminal: {argv: ['/bin/sh'], ...plan.terminal}});
        res.writeHead(200, {'Content-Type': types['.json']!, 'Content-Length': Buffer.byteLength(fake)}).end(fake);
        return;
      }
      try {
        const file = resolve(directory, path);
        if (!file.startsWith(directory + sep)) {res.writeHead(404).end();return;}
        const {size} = statSync(file);
        const range = req.headers.range;
        const match = range?.match(/^bytes=(\d+)-(\d+)$/);
        if (range && (!match || +match[1] > +match[2] || +match[2] >= size)) {
          res.writeHead(416).end(); return;
        }
        const start = match ? +match[1] : 0, end = match ? +match[2] : size - 1;
        res.writeHead(match ? 206 : 200, {'Content-Length': end - start + 1,
          'Content-Type': types[extname(path)] ?? 'application/octet-stream',
          ...(match ? {'Content-Range': 'bytes ' + start + '-' + end + '/' + size} : {})});
        const stream = createReadStream(file, {start, end});
        stream.once('error', error => res.destroy(error));
        res.once('close', () => stream.destroy());
        if ((trial === 'manifest' && path === systemManifestPath) ||
            (trial === 'kernel' && path === 'ricebox/system/kernel.object' && start === 0)) {
          let first = true;
          for await (const bytes of stream) {
            if (first) {bytes[0] ^= 1; first = false;}
            res.write(bytes);
          }
          res.end();
        } else stream.pipe(res);
      } catch {
        if (res.headersSent) res.destroy();
        else res.writeHead(404).end();
      }
    });
    await new Promise<void>((ready, reject) => host.listen(0, '127.0.0.1', ready).once('error', reject));
    const address = host.address();
    assert(address && typeof address !== 'string');
    const url = (trial: Trial) => 'http://127.0.0.1:' + address.port + '/site/' + trial + '/';

    try {
      const browser = await chromium.launch({executablePath, headless: true,
        chromiumSandbox: process.env.RICEBOX_STARTER_CHROME_NO_SANDBOX !== '1',
        args: ['--disable-gpu', '--in-process-gpu', '--disable-software-rasterizer',
          '--disable-dev-shm-usage', '--disable-background-networking'],
        ignoreDefaultArgs: ['--unsafely-disable-devtools-self-xss-warnings', '--enable-unsafe-swiftshader']});
      try {
        const page = await browser.newPage();
        await page.addInitScript(entry => {
          const receipts: {type: string; status?: number}[] = [];
          Object.assign(globalThis, {systemPromptReceipts: receipts});
          const NativeWorker = globalThis.Worker;
          globalThis.Worker = class extends NativeWorker {
            constructor(address: string | URL, options?: WorkerOptions) {
              super(address, options);
              const path = new URL(address, location.href).pathname;
              if (!path.endsWith('/' + entry)) return;
              this.addEventListener('message', ({data}) => {
                if (['boot-assets', 'ready', 'output-boundary', 'exit'].includes(data?.type))
                  receipts.push({type: data.type, ...(data.type === 'exit' ? {status: data.status} : {})});
              });
            }
          };
        }, publishedWorkerPath);
        const status = page.locator('#status'), input = page.locator('#line');
        for (const trial of ['old', 'manifest', 'kernel'] as const) {
          await page.goto(url(trial));
          await expect(status).toHaveAttribute('data-phase', 'error', {timeout: 15_000});
          await expect(input).toBeDisabled();
          const paths = requests.filter(r => r.trial === trial).map(r => r.path);
          assert(!paths.includes('ricebox/system/vm.object') && !paths.includes('ricebox/system/compiler.object'));
          assert.equal(paths.includes(publishedWorkerPath), trial !== 'old');
        }
        await page.goto(url('retire'));
        await expect.poll(() => requests.some(r => r.trial === 'retire' && r.path === systemManifestPath)).toBe(true);
        await page.getByRole('button', {name: 'End guest'}).click();
        await expect(status).toHaveText('Guest admission closed.');
        await expect(input).toBeDisabled();
        console.log('Real Starter: old profile, bad manifest/kernel and retirement rejected before guest execution');

        await page.goto(url('valid'));
        await expect(status).toHaveText('Booting Linux…', {timeout: 30_000});
        await expect(input).toBeDisabled();
        await expect(status).toHaveAttribute('data-phase', 'attached', {timeout: 900_000})
          .catch(async error => {
            const shown = await status.innerText({timeout: 1000}).catch(() => 'Browser renderer unavailable');
            const guest = await page.locator('#output').innerText({timeout: 1000}).catch(() => '');
            throw new Error(shown + '\nGuest terminal tail:\n' + guest.slice(-6000), {cause: error});
          });
        assert.deepEqual(await page.evaluate(() =>
          (globalThis as typeof globalThis & {systemPromptReceipts: unknown[]}).systemPromptReceipts),
          [{type: 'boot-assets'}, {type: 'ready'}]);
        const rows = page.locator('.vt-row');
        const nonce = randomUUID();
        assert(!(await rows.allTextContents()).some(text => text.includes(nonce)));
        console.log('Real guest READY arrived on the control lane; sending the DOM input challenge');
        await input.focus();
        await page.keyboard.insertText("if (true >/dev/ttyS1) 2>/dev/null; then echo BAD; " +
          "else printf '\\nSODS %s\\n' '" + nonce + "'; fi; exit 37");
        await input.press('Enter');
        await expect.poll(async () => (await rows.allTextContents()).map(text => text.trim())
          .filter(text => text === 'SODS ' + nonce), {timeout: 25_000}).toEqual(['SODS ' + nonce])
          .catch(async error => {
            const guest = await page.locator('#output').innerText({timeout: 1000}).catch(() => '');
            throw new Error('Missing exact tty result from sent input:\n' + guest.slice(-6000), {cause: error});
          });
        await expect(status).toHaveText('The Linux guest exited (wait status 9472).', {timeout: 15_000});
        await expect(input).toBeDisabled();
        const receipt = await page.evaluate(() =>
          (globalThis as typeof globalThis & {systemPromptReceipts: unknown[]}).systemPromptReceipts);
        assert.deepEqual(receipt, [{type: 'boot-assets'}, {type: 'ready'},
          {type: 'output-boundary'}, {type: 'exit', status: 37 << 8}]);
        const paths = requests.filter(r => r.trial === 'valid').map(r => r.path);
        assert.equal(paths.filter(path => path === publishedWorkerPath).length, 1);
        assert(paths.includes(systemManifestPath) && paths.includes('ricebox/system/initramfs.object'));
        assert(requests.every(r => !forbidden.test(r.path)));
        console.log('Real Starter and Chrome: one Sods Worker, guest tty challenge, protected control port, raw wait status 9472, three failed pins/profiles and retirement');
      } finally { await browser.close(); }
    } finally { host.closeAllConnections(); await new Promise<void>(done => host.close(() => done())); }
  });
