// Check the exact indexed startup hardware-independent execution contract with
// an authenticated installed artifact and a real browser, without network egress.
import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {lstatSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {networkInterfaces, tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {chromium, expect} from '@playwright/test';
import {launchPublished} from '../../deployment/indexed.ts';
import {readLaunch} from '../../format/activation.ts';
import {preview} from '../../starter/preview.ts';

assert.equal(process.argv.length, 4, 'usage: indexed-sods-browser.mjs BUNDLE CHROMIUM');
assert.ok(Object.values(networkInterfaces()).flat().every(a => a?.internal), 'run with loopback only');
const [bundle, browserBinary] = process.argv.slice(2).map(x => resolve(x));
const payload = join(bundle, 'payload');
const manifest = JSON.parse(readFileSync(join(payload, 'manifest.json'), 'utf8'));
const {stagePlan} = await import(pathToFileURL(join(payload, 'modules/ricebox/distribution/starter/stage.js')).href);
function files(dir, prefix = '') {
  return readdirSync(join(dir, prefix), {withFileTypes: true}).flatMap(e => {
    const name = prefix + e.name;
    return e.isDirectory() ? files(dir, name + '/') : [[name, lstatSync(join(dir, name)).size]];
  });
}
const work = mkdtempSync(join(tmpdir(), 'indexed-sods-browser-'));
const site = join(work, 'site');
const evidence = {};
try {
  const guest = {...manifest.guest, directory: join(payload, 'guest')};
  await stagePlan({guest, bundled: true, terminal: {argv: ['/bin/bash', '-i'], cols: 90, rows: 30, autoStart: true}}, site);
  const planFile = join(site, 'ricebox-starter.json'), htmlFile = join(site, 'index.html');
  const plan = JSON.parse(readFileSync(planFile, 'utf8'));
  const html = readFileSync(htmlFile, 'utf8');
  assert.equal(plan.v, 3);
  const source = readLaunch(plan.activation.body);
  assert.ok(source.first, 'test starting point is a sealed Bash launch');
  const program = source.program;
  const profile = 'indexed-sods-v1';
  assert.ok(manifest.worker.profiles.includes(profile));
  const readPage = name => readFileSync(join(site, 'ricebox', name));
  const activation = await launchPublished(source.root, program, '/bin/bash', null, readPage, profile);
  assert.equal(readLaunch(activation.body).execProfile, profile);
  assert.throws(() => readLaunch(JSON.stringify({...source, execProfile: profile})), /Invalid indexed execution profile/);
  assert.throws(() => readLaunch(JSON.stringify({...source, first: null, execProfile: 'wrong'})), /Invalid indexed execution profile/);
  const browser = await chromium.launch({executablePath: browserBinary, headless: true, chromiumSandbox: true,
    timeout: 25_000, args: ['--disable-background-networking'],
    ignoreDefaultArgs: ['--unsafely-disable-devtools-self-xss-warnings','--enable-unsafe-swiftshader']});
  try {
    async function run(name, pin, argv, check) {
      writeFileSync(planFile, JSON.stringify({...plan, activation: pin, terminal: {...plan.terminal, argv}}) + '\n');
      writeFileSync(htmlFile, html.replace(plan.activation.sha256, pin.sha256));
      const stop = new AbortController();
      await preview(site, new Map(files(site)), stop.signal, async target => {
        const origin = new URL(target).origin;
        const context = await browser.newContext({serviceWorkers: 'block'});
        const external = [];
        try {
          await context.route('**/*', request => {
            if (new URL(request.request().url()).origin === origin) return request.continue();
            external.push(request.request().url());
            return request.abort();
          });
          const page = await context.newPage();
          await page.addInitScript(() => {
            window.apartModes = [];
            const W = window.Worker;
            window.Worker = class extends W {
              constructor(...a) {
                super(...a);
                this.addEventListener('message', ({data}) => {
                  if (data?.type === 'threads') window.apartModes.push(data.apart);
                });
              }
            };
          });
          await page.goto(target);
          const status = page.getByRole('status');
          await check(page, status);
          assert.deepEqual(external, []);
          evidence[name] = await page.evaluate(() => window.apartModes);
        } finally {
          await context.close();
          stop.abort();
        }
      });
    }

    await run('wrongPin', {...activation, sha256: '0'.repeat(64)}, ['/bin/bash','-i'], async (_page, status) => {
      await expect(status).toContainText('Bad published bootstrap digest');
    });
    await run('wrongPath', activation, ['/bin/sh','-i'], async (_page, status) => {
      await expect(status).toContainText('does not match the pinned startup executable');
    });
    const nonce = randomBytes(12).toString('hex');
    await run('bash', activation, ['/bin/bash','-i'], async (page, status) => {
      await expect(status).toHaveText('Connected to the guest terminal.', {timeout: 35_000});
      const screen = page.getByRole('region', {name: 'Guest terminal screen'});
      const input = page.getByRole('textbox', {name: 'Guest terminal input'});
      const command = async text => { await input.pressSequentially(text); await input.press('Enter'); };
      await command(`printf '\\nBASH=%s\\n' "$BASH_VERSION"; printf '%s' ${nonce} > /tmp/cut; printf '\\n'; cat /tmp/cut; printf '\\n'; stty size`);
      await expect(screen.getByText(nonce, {exact: true})).toBeVisible({timeout: 20_000});
      await expect(screen.getByText('30 90', {exact: true})).toBeVisible({timeout: 15_000});
      const bash = screen.getByText(/^BASH=[0-9]+\./);
      await expect(bash).toBeVisible();
      evidence.bashVersion = await bash.textContent();
      await command("cp /usr/bin/busybox /tmp/copied-program; /tmp/copied-program true; printf '\\nCOPY=%d\\n' \"$?\"");
      await expect(screen.getByText('COPY=126', {exact: true})).toBeVisible({timeout: 15_000});
      evidence.copiedExecutableDenied = true;
      await command('exit');
      await expect(status).toHaveAttribute('data-phase', 'closed');
    });
    assert.deepEqual(evidence.wrongPin, []);
    assert.deepEqual(evidence.wrongPath, []);
    assert.deepEqual(evidence.bash, [false]);
    console.log(JSON.stringify({...evidence, browser: browser.version(), nonce, index: manifest.guest.indexSha256, profile}));
  } finally { await browser.close(); }
} finally { rmSync(work, {recursive: true, force: true}); }
