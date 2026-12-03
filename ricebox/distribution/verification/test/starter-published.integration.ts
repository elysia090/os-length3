// An installed, stage-verified Ricebox release, not a mock guest. Use the same
// site bytes for inline and shared modes. Never serve beyond loopback.
import assert from 'node:assert/strict';
import {createReadStream, lstatSync, readFileSync, statSync} from 'node:fs';
import {createServer, type Server} from 'node:http';
import {join, resolve, sep, extname} from 'node:path';
import test from 'node:test';
import {chromium, expect} from '@playwright/test';
import {legacyBrowserEntries} from '../../deployment/assets.ts';
import {aotObjects} from '../../format/aot-frames.ts';
import {readLaunch, type PublishedActivation} from '../../format/activation.ts';
import {publishedCpuPath, publishedWorkerPath} from '../../format/worker-route.ts';

const types: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json',
};
const unavailable = new Set(['ricebox/webroot.json', 'ricebox/muk.json', ...legacyBrowserEntries.map(name => 'ricebox-js/' + name)]);
const publishedWorker = publishedWorkerPath;
type Case = 'valid' | 'old' | 'missing' | 'mixed' | 'generation' | 'missing-image' | 'corrupt-index' | 'retire';
const cases = new Set<Case>(['valid', 'old', 'missing', 'mixed', 'generation', 'missing-image', 'corrupt-index', 'retire']);

test('the installed published Starter owns activation and real TTY without a prior loader or sidecars', {timeout: 180_000}, async () => {
  const site = process.env.RICEBOX_PUBLISHED_STARTER_SITE, executablePath = process.env.RICEBOX_STARTER_CHROME;
  assert.ok(site && executablePath, 'Supply a staged published Starter and stock Chrome');
  const directory = resolve(site);
  const text = readFileSync(join(directory, 'ricebox-starter.json'), 'utf8');
  const plan = JSON.parse(text) as {v: number; activation: PublishedActivation; writableHome: boolean; terminal: {argv: string[]}};
  assert.equal(plan.v, 3);
  const launch = readLaunch(plan.activation.body), {root, first} = launch;
  const {maker} = root;
  unavailable.add('ricebox/index-' + root.generation + '.json');
  for (const old of unavailable) assert.equal(lstatSync(join(directory, old), {throwIfNoEntry: false}), undefined, old + ' escaped stage');
  assert.ok(first && plan.terminal.argv[0] === '/bin/sh', 'Use the default published shell for the witness');
  const firstBody = aotObjects(first.wasm)[0]!.path;
  const blocked = 'ricebox/' + maker.path;
  const requests: {mode: string; trial: Case; path: string; status: number; range?: string}[] = [];
  let delayIndex = true;

  const host: Server = createServer((req, res) => {
    const [mode, trial, ...parts] = new URL(req.url ?? '', 'http://localhost').pathname.slice(1).split('/');
    if (!['inline', 'shared'].includes(mode) || !cases.has(trial as Case)) { res.writeHead(404).end(); return; }
    const path = parts.join('/') || 'index.html';
    const respond = (status: number, headers: Record<string, number | string> = {}) => {
      requests.push({mode, trial: trial as Case, path, status, range: req.headers.range});
      if (mode === 'shared') res.setHeader('Cross-Origin-Opener-Policy', 'same-origin').setHeader('Cross-Origin-Embedder-Policy', 'require-corp');
      return res.writeHead(status, {'Cache-Control': 'no-store',
        'Content-Security-Policy': "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; object-src 'none'; base-uri 'none'",
        ...headers});
    };
    if (req.method !== 'GET' || unavailable.has(path) || (trial === 'missing-image' && path === 'ricebox/' + firstBody)) {
      respond(404).end(); return;
    }
    if (path === 'ricebox-starter.json') {
      if (trial === 'missing') { respond(404).end(); return; }
      const old = {v: 1, generation: root.generation, makerSha256: maker.sha256, program: launch.program,
        writableHome: plan.writableHome, terminal: plan.terminal};
      const body = trial === 'old' ? JSON.stringify(old) : trial === 'mixed' ? JSON.stringify({...plan, generation: '0'.repeat(64)})
        : trial === 'generation' ? JSON.stringify({...plan, activation: {...plan.activation, sha256: '0'.repeat(64)}})
          : trial === 'corrupt-index' ? JSON.stringify({...plan, activation: {...plan.activation, body: plan.activation.body + ' '}}) : text;
      respond(200, {'Content-Type': types['.json']!}).end(body); return;
    }
    if (trial === 'retire' && delayIndex && path === blocked) {
      requests.push({mode, trial: 'retire', path, status: 0});
      return; // held until the owner aborts or the Browser closes; no live server escapes test cleanup
    }
    try {
      const file = resolve(directory, path), info = statSync(file);
      if (!file.startsWith(directory + sep) || !info.isFile()) { respond(404).end(); return; }
      const {size} = info;
      const type = types[extname(path)] ?? 'application/octet-stream';
      const range = req.headers.range;
      if (range) {
        const m = /^bytes=(\d+)-(\d+)$/.exec(range), start = Number(m?.[1]), end = Number(m?.[2]);
        if (!m || start > end || end >= size) { respond(416, {'Content-Range': 'bytes */' + size}).end(); return; }
        createReadStream(file, {start, end}).pipe(respond(206, {'Content-Type': type, 'Content-Length': end - start + 1,
          'Content-Range': 'bytes ' + start + '-' + end + '/' + size}));
      } else createReadStream(file).pipe(respond(200, {'Content-Type': type, 'Content-Length': size}));
    } catch { respond(404).end(); }
  });
  await new Promise<void>((ready, reject) => host.listen(0, '127.0.0.1', ready).once('error', reject));
  const address = host.address();
  assert.ok(address && typeof address !== 'string');
  const origin = 'http://127.0.0.1:' + address.port;
  try {
    const browser = await chromium.launch({executablePath, headless: true, chromiumSandbox: true,
      timeout: 25_000, ignoreDefaultArgs: ['--unsafely-disable-devtools-self-xss-warnings', '--enable-unsafe-swiftshader']});
    try {
      for (const mode of ['inline', 'shared']) {
        const page = await browser.newPage();
        await page.addInitScript(entry => {
          const flags: boolean[] = [];
          Object.assign(globalThis,{__riceboxSharedWitness:flags});
          const RealWorker = Worker;
          globalThis.Worker = class extends RealWorker {
            constructor(resource: string | URL, options?: WorkerOptions) {
              super(resource,options);
              if (new URL(resource,location.href).pathname.endsWith('/'+entry)) {
                this.addEventListener('message', ({data}) => {if (data?.type==='threads') flags.push(data.apart);});
              }
            }
          };
        }, publishedWorker);
        try {
          const url = (trial: Case) => origin + '/' + mode + '/' + trial + '/';
          const input = page.locator('#line'), status = page.locator('#status');
          const row = (pattern: RegExp) => page.locator('.vt-row').filter({hasText: pattern});
          const cmd = async (line: string) => { await input.pressSequentially(line); await input.press('Enter'); };
          await page.goto(url('valid'), {waitUntil: 'domcontentloaded'});
          assert.equal(await page.evaluate(() => crossOriginIsolated), mode === 'shared');
          await expect(status).toHaveAttribute('data-phase', 'attached', {timeout: 30_000});
          await expect(row(/^\/ # *$/)).toHaveCount(1, {timeout: 15_000});
          assert.deepEqual(await page.evaluate(() => {
            const before = new ArrayBuffer(0);
            const after = structuredClone(before, {transfer: [before]});
            return [before.resizable, before.detached, after.detached];
          }), [false, true, false]);
          const throughPrompt = requests.filter(r=>r.mode===mode && r.trial==='valid');
          assert.ok(!throughPrompt.some(r=>r.path.startsWith('ricebox/namespace/')), 'invariant boot spines were already in the authenticated envelope');
          await cmd("cat /etc/passwd");
          await expect(row(/^root:/)).toHaveCount(1);
          const packs = requests.filter(r=>r.mode===mode && r.trial==='valid' && r.path.includes('/packs/'));
          assert.ok(packs.length > 0 && packs.every(r=>/^bytes=[1-9]/.test(r.range ?? '')), 'demanded member without its pack table');
          await cmd("printf 'ACT_DATA\\n' > /tmp/activate; cat /tmp/activate");
          await expect(row(/^ACT_DATA *$/)).toHaveCount(1, {timeout: 15_000});
          await cmd("printf '\\nACT_TTY=%s\\n' \"$(stty size)\"");
          await expect(row(/^ACT_TTY=\d+ \d+ *$/)).toHaveCount(1, {timeout: 15_000});
          await cmd("printf 'int main(void){return 37;}\\n' >/tmp/a.c; gcc /tmp/a.c -o /tmp/a && /tmp/a; printf '\\nACT_GCC=%s\\n' \"$?\"");
          await expect(row(/^ACT_GCC=37 *$/)).toHaveCount(1, {timeout: 45_000});
          await cmd('exit 0');
          await expect(status).toHaveText('Guest admission closed.');
          await page.getByRole('button', {name: 'Start a new guest'}).click();
          await expect(status).toHaveAttribute('data-phase', 'attached', {timeout: 30_000});
          await cmd("test ! -e /tmp/activate && printf '\\nACT_FRESH\\n'");
          await expect(row(/^ACT_FRESH *$/)).toHaveCount(1);
          await page.getByRole('button', {name: 'End guest'}).click();
          await expect(status).toHaveText('Guest admission closed.');

          const actual = await page.evaluate(() => (globalThis as typeof globalThis & {__riceboxSharedWitness: boolean[]}).__riceboxSharedWitness);
          assert.ok(actual.length > 0 && actual.every(value=>value===(mode==='shared')), JSON.stringify(actual));
          assert.equal(requests.some(r=>r.mode===mode && r.trial==='valid' && r.path===publishedCpuPath && r.status===200),
            mode === 'shared', 'the nested site serves its real CPU Worker only in the shared profile');
          const validRequests = requests.filter(r=>r.mode===mode && r.trial==='valid').map(r=>r.path);
          for (const absent of ['guest-worker.js','published-activation.js','indexed-tree.js']) {
            assert.ok(!validRequests.includes('ricebox-js/distribution/runtime/'+absent), 'unbundled graph request: '+absent);
          }

          for (const trial of ['old', 'missing', 'mixed', 'generation', 'missing-image', 'corrupt-index'] as const) {
            await page.goto(url(trial), {waitUntil: 'domcontentloaded'});
            await expect(status).toHaveAttribute('data-phase', 'error', {timeout: 30_000});
            await expect(input).toBeDisabled();
            const seen = requests.filter(request => request.mode === mode && request.trial === trial).map(request => request.path);
            assert.equal(seen.includes(publishedWorker), trial === 'missing-image' || trial === 'corrupt-index', JSON.stringify(seen));
            if (trial === 'corrupt-index') assert.ok(!seen.some(path=>path.startsWith('ricebox/')), 'a wrong envelope could not name any demand');
          }
          delayIndex = true;
          await page.goto(url('retire'), {waitUntil: 'domcontentloaded'});
          await expect.poll(() => requests.some(r => r.trial === 'retire' && r.status === 0 && r.mode === mode)).toBe(true);
          await page.getByRole('button', {name: 'End guest'}).click();
          await expect(status).toHaveText('Guest admission closed.');
          await expect(input).toBeDisabled();
          delayIndex = false;
          await page.getByRole('button', {name: 'Start a new guest'}).click();
          await expect(status).toHaveAttribute('data-phase', 'attached', {timeout: 30_000});
          await cmd("printf '\\nACT_RECOVERED\\n'");
          await expect(row(/^ACT_RECOVERED *$/)).toHaveCount(1);
          await page.getByRole('button', {name: 'End guest'}).click();
          await expect(status).toHaveText('Guest admission closed.');
          const admitted = requests.filter(request => request.mode === mode && request.trial === 'valid').map(request => request.path);
          for (const dependency of [publishedWorker, 'ricebox/' + maker.path,
            'ricebox/' + root.translator.path, 'ricebox/' + firstBody]) assert.ok(admitted.includes(dependency), dependency);
          console.log(mode, 'accepted generated ELF and closed/reopened the sole activation owner;', new Set(admitted).size, 'distinct requests including command-demand assets');
        } finally { await page.close(); }
      }
      assert.deepEqual(requests.filter(request => unavailable.has(request.path)), []);
    } finally { await browser.close(); }
  } finally { host.closeAllConnections(); await new Promise<void>(done => host.close(() => done())); }
});
