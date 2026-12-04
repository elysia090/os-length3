// Run the CLI-staged Starter in real Chromium, not an alternate Worker or a
// fake guest. All assets and failure variants are served only on loopback.
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {createReadStream, readFileSync, statSync} from 'node:fs';
import {createServer} from 'node:http';
import {extname, resolve, sep} from 'node:path';
import test from 'node:test';
import {chromium, expect, type Page} from '@playwright/test';
import {publishedWorkerPath} from '../../format/worker-route.ts';
import {systemManifestPath} from '../../format/system-prompt-route.ts';
import {exerciseWorkspaceDurability} from './starter-workspace-proof.ts';

type Trial = 'valid' | 'old' | 'manifest' | 'kernel' | 'retire' | 'stale' | 'reopen' | 'contended';
const trials = new Set<Trial>(['valid', 'old', 'manifest', 'kernel', 'retire', 'stale', 'reopen', 'contended']);
const durability = process.env.RICEBOX_SYSTEM_STARTER_DURABILITY;
assert(durability === undefined || durability === 'abrupt' || durability === 'held-error',
  'Unknown system Starter durability experiment');
const types: Record<string, string> = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json',
};
const forbidden = /(?:^|\/)(?:muk\.json|webroot\.json|root\.js|guest-worker\.js|tslinux|published-activation\.js)(?:$|\/)/;

test(durability ? 'the staged Starter honors real workspace durability: ' + durability :
  'the staged Starter consumes a genuine system Sods terminal and one guest wait result',
  {timeout: durability === 'abrupt' ? 2_100_000 : 1_050_000}, async () => {
    const staged = process.env.RICEBOX_SYSTEM_STARTER_SITE, executablePath = process.env.RICEBOX_STARTER_CHROME;
    assert(staged && executablePath, 'Supply the CLI-staged system site and stock Chromium');
    const directory = resolve(staged);
    const plan = JSON.parse(readFileSync(resolve(directory, 'ricebox-starter.json'), 'utf8'));
    assert.equal(plan.v, 4);
    const seeded = process.env.RICEBOX_SYSTEM_STARTER_WORKSPACE_SEED;
    const workspaceValue = process.env.RICEBOX_SYSTEM_STARTER_WORKSPACE_VALUE;
    const workspace = seeded && readFileSync(seeded);
    assert.equal(plan.workspace, workspace ? 'required' : undefined);
    if (durability) assert(workspace, 'Durability requires one explicit writable workspace');
    if (workspace && !durability) assert.match(workspaceValue ?? '', /^[a-f0-9]{16}$/);
    const opfs = 'ricebox-starter-test-' + randomUUID();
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
      if (path === 'witness-volume.ext4' && workspace) {
        res.writeHead(200, {'Content-Type': 'application/octet-stream',
          'Content-Length': workspace.length}).end(workspace);
        return;
      }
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
        const context = await browser.newContext();
        const page = await context.newPage();
        // Establish shared-origin participants before paying for a cold boot.
        const competing = durability ? await context.newPage() : undefined;
        if (competing) await page.bringToFront();
        await context.addInitScript(entry => {
          const receipts: {type: string; status?: number}[] = [];
          const challenges: string[] = [];
          const outputDecoder = new TextDecoder(), inputDecoder = new TextDecoder();
          const trace = {output: '', input: [] as string[]};
          Object.assign(globalThis, {systemPromptReceipts: receipts, systemWorkspaceChallenges: challenges,
            systemPromptTrace: trace});
          const NativeWorker = globalThis.Worker;
          globalThis.Worker = class extends NativeWorker {
            constructor(address: string | URL, options?: WorkerOptions) {
              super(address, options);
              const path = new URL(address, location.href).pathname;
              if (!path.endsWith('/' + entry)) return;
              Object.assign(globalThis, {systemPromptOwner: this});
              this.addEventListener('message', ({data}) => {
                if (data?.type === 'workspace') challenges.push(data.challenge);
                if (data?.type === 'output' && data.bytes instanceof Uint8Array)
                  trace.output = (trace.output + outputDecoder.decode(data.bytes, {stream: true})).slice(-8192);
                if (['workspace', 'boot-assets', 'ready', 'output-boundary', 'exit'].includes(data?.type))
                  receipts.push({type: data.type, ...(data.type === 'exit' ? {status: data.status} : {})});
              });
            }
            postMessage(message: {type?: string; challenge?: string; bytes?: Uint8Array},
                options?: StructuredSerializeOptions | Transferable[]) {
              if (this === (globalThis as typeof globalThis & {systemPromptOwner: Worker}).systemPromptOwner &&
                  message?.type === 'input' && message.bytes instanceof Uint8Array) {
                if (trace.input.length === 8) trace.input.shift();
                trace.input.push(inputDecoder.decode(message.bytes).slice(-1024));
              }
              if (location.pathname.endsWith('/stale/') && message?.type === 'workspace')
                message = {...message, challenge: 'definitely-not-this-session'};
              return Array.isArray(options) ? super.postMessage(message, options) : super.postMessage(message, options);
            }
          };
        }, publishedWorkerPath);
        const status = page.locator('#status'), input = page.locator('#line');
        const receipts = (target: Page = page) => target.evaluate(() =>
          (globalThis as typeof globalThis & {systemPromptReceipts: unknown[]}).systemPromptReceipts);
        let seededOnce = false;
        async function visit(trial: Trial, target: Page = page) {
          await target.goto(url(trial));
          if (!workspace) return;
          await expect(target.locator('#status')).toHaveText('Supply a workspace to start this Linux guest.');
          assert(!requests.some(r => r.trial === trial && r.path === publishedWorkerPath));
          await target.evaluate(async ({opfs, seed, modulePath, seedUrl}) => {
            // Test-only external owner. The actual staged module gets exactly
            // one already selected capability and has no discovery function.
            const root = await navigator.storage.getDirectory();
            const file = await root.getFileHandle(opfs, {create: seed});
            if (seed) {
              const response = await fetch(seedUrl);
              if (!response.ok) throw new Error('Missing workspace seed');
              const writer = await file.createWritable();
              await writer.write(await response.arrayBuffer());
              await writer.close();
            }
            const {startWithWorkspace} = await import(modulePath) as {
              startWithWorkspace(file: FileSystemFileHandle): Promise<void>;
            };
            await startWithWorkspace(file);
          }, {opfs, seed: !seededOnce, seedUrl: url(trial) + 'witness-volume.ext4',
            modulePath: url(trial) + 'ricebox-js/distribution/starter/shell.js'});
          seededOnce = true;
        }
        for (const trial of ['old', 'manifest', 'kernel'] as const) {
          await visit(trial);
          await expect(status).toHaveAttribute('data-phase', 'error', {timeout: 15_000});
          await expect(input).toBeDisabled();
          const paths = requests.filter(r => r.trial === trial).map(r => r.path);
          assert(!paths.includes('ricebox/system/vm.object') && !paths.includes('ricebox/system/compiler.object'));
          assert.equal(paths.includes(publishedWorkerPath), trial !== 'old');
          assert.deepEqual(await receipts(), []);
        }
        if (workspace) {
          await visit('stale');
          await expect(status).toHaveText(/Invalid or stale system workspace authorization/, {timeout: 15_000});
          await expect(input).toBeDisabled();
          assert.deepEqual(await receipts(), [{type: 'workspace'}]);
          const paths = requests.filter(r => r.trial === 'stale').map(r => r.path);
          assert(!paths.includes('ricebox/system/initramfs.object'));
        }
        await visit('retire');
        await expect.poll(() => requests.some(r => r.trial === 'retire' && r.path === systemManifestPath)).toBe(true);
        await page.getByRole('button', {name: 'End guest'}).click();
        await expect(status).toHaveText('Guest admission closed.');
        await expect(input).toBeDisabled();
        console.log('Real Starter: old profile, bad manifest/kernel and retirement rejected before guest execution');

        const ready = [...(workspace ? [{type: 'workspace'}] : []), {type: 'boot-assets'}, {type: 'ready'}];
        async function attached(trial: 'valid' | 'reopen') {
          await visit(trial);
          await expect(status).toHaveText('Booting Linux…', {timeout: 30_000});
          await expect(input).toBeDisabled();
          await expect(status).toHaveAttribute('data-phase', 'attached', {timeout: 900_000})
            .catch(async error => {
              const shown = await status.innerText({timeout: 1000}).catch(() => 'Browser renderer unavailable');
              const guest = await page.locator('#output').innerText({timeout: 1000}).catch(() => '');
              throw new Error(shown + '\nGuest terminal tail:\n' + guest.slice(-6000), {cause: error});
            });
          assert.deepEqual(await receipts(), ready);
        }
        function checkAssets(trial: 'valid' | 'reopen') {
          const paths = requests.filter(r => r.trial === trial).map(r => r.path);
          assert.equal(paths.filter(path => path === publishedWorkerPath).length, 1);
          assert(paths.includes(systemManifestPath) && paths.includes('ricebox/system/initramfs.object'));
        }
        await attached('valid');
        if (durability) {
          // Both independently validate and grant the same file, but only
          // the owner already holding the handle can reach guest boot.
          assert(competing);
          const challenges = (target: Page) => target.evaluate(() =>
            (globalThis as typeof globalThis & {systemWorkspaceChallenges: string[]}).systemWorkspaceChallenges);
          try {
            await visit('contended', competing);
            await expect(competing.locator('#status')).toHaveAttribute('data-phase', 'error', {timeout: 15_000});
            await expect(competing.locator('#status')).toHaveText(/createSyncAccessHandle.*(?:another|already|exclusive)/i);
            assert.deepEqual(await receipts(competing), [{type: 'workspace'}]);
            const [a] = await challenges(page), [b] = await challenges(competing);
            assert.match(b ?? '', /^[a-f0-9]{32}$/);
            assert.notEqual(a, b);
            const paths = requests.filter(r => r.trial === 'contended').map(r => r.path);
            assert(paths.includes(publishedWorkerPath) && paths.includes('ricebox/system/vm.object'));
            assert(!paths.includes('ricebox/system/initramfs.object'));
          } finally { await competing.close(); }
          await page.bringToFront();
          await expect(status).toHaveAttribute('data-phase', 'attached');
          assert.deepEqual(await receipts(), ready);
          console.log('A second real workspace grant was refused by the native exclusive handle; first guest remains attached');
          await exerciseWorkspaceDurability(page, durability, () => attached('reopen'), receipts, ready);
          assert.equal(requests.filter(r => r.path === 'witness-volume.ext4').length, 1);
          checkAssets('valid');
          if (durability === 'abrupt') checkAssets('reopen');
          assert(requests.every(r => !forbidden.test(r.path)));
          return;
        }
        const rows = page.locator('.vt-row');
        const nonce = randomUUID();
        assert(!(await rows.allTextContents()).some(text => text.includes(nonce)));
        console.log('Real guest READY arrived on the control lane; sending the DOM input challenge');
        await input.focus();
        const proof = workspace
          ? "read -r workspace < ./workspace-proof && printf '\\nSODS %s %s\\n' '" + nonce + "'" + ' "$workspace"'
          : "printf '\\nSODS %s\\n' '" + nonce + "'";
        const expected = 'SODS ' + nonce + (workspace ? ' ' + workspaceValue : '');
        await page.keyboard.insertText("if (true >/dev/ttyS1) 2>/dev/null; then echo BAD; else " + proof + "; fi; exit 37");
        await input.press('Enter');
        await expect.poll(async () => (await rows.allTextContents()).map(text => text.trim())
          .filter(text => text === expected), {timeout: 25_000}).toEqual([expected])
          .catch(async error => {
            const guest = await page.locator('#output').innerText({timeout: 1000}).catch(() => '');
            throw new Error('Missing exact tty result from sent input:\n' + guest.slice(-6000), {cause: error});
          });
        await expect(status).toHaveText('The Linux guest exited (wait status 9472).', {timeout: 15_000});
        await expect(input).toBeDisabled();
        assert.deepEqual(await receipts(), [...ready, {type: 'output-boundary'}, {type: 'exit', status: 37 << 8}]);
        assert.equal(requests.filter(r => r.path === 'witness-volume.ext4').length, workspace ? 1 : 0);
        checkAssets('valid');
        assert(requests.every(r => !forbidden.test(r.path)));
        console.log('Real Starter and Chrome: one Sods Worker, guest tty challenge, protected control port, raw wait status 9472, three failed pins/profiles and retirement');
        if (workspace) console.log('Selected OPFS workspace: actual Linux mount and /work file from that grant; stale challenge blocked before boot, no seed fallback');
      } finally { await browser.close(); }
    } finally { host.closeAllConnections(); await new Promise<void>(done => host.close(() => done())); }
  });
