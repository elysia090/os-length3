// Run in a network namespace with loopback only. The browser opener is the
// only program on the consumer PATH: this does not find host Node or npm.
import assert from 'node:assert/strict';
import {spawn, spawnSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync} from 'node:fs';
import {networkInterfaces, tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {setTimeout as pause} from 'node:timers/promises';
import {chromium, expect} from '@playwright/test';

assert.ok(process.argv.length === 4, 'usage: standalone-offline.mjs BUNDLE CHROMIUM');
assert.ok(Object.values(networkInterfaces()).flat().every(a => a?.internal), 'use a network namespace with only loopback');
const [source, browserBinary] = process.argv.slice(2).map(p => resolve(p));
const work = mkdtempSync(join(tmpdir(), 'ricebox-offline-'));
const bundle = join(work, 'moved Ricebox');
const config = join(work, 'external workspace');
const path = join(work, 'bin'), opened = join(work, 'opened'), stage = join(work, 'stage');
const report = {};
try {
  cpSync(source, bundle, {recursive: true});
  for (const dir of [config, path, stage]) mkdirSync(dir);
  const manifest = JSON.parse(readFileSync(join(bundle, 'payload/manifest.json'), 'utf8'));
  const geo = {cols: 97, rows: 32, autoStart: false};
  const pin = {webrootSha256: manifest.guest.webrootSha256, mukSha256: manifest.guest.mukSha256};
  const configuration = join(config, 'ricebox.json');
  const configBytes = JSON.stringify({guest: pin, terminal: geo});
  writeFileSync(configuration, configBytes);
  writeFileSync(join(config, 'owner.txt'), 'this host file was not granted to the guest\n');
  writeFileSync(join(path, 'xdg-open'), '#!/bin/sh\nset -eu\n[ "$#" = 1 ]\nprintf "%s\\n" "$1" > "$RICEBOX_TEST_OPEN"\n',
    {mode: 0o755});
  const env = {PATH: path, HOME: work, TMPDIR: stage, RICEBOX_TEST_OPEN: opened};
  const launch = join(bundle, 'ricebox');
  const run = (...args) => spawnSync(launch, args, {env, encoding: 'utf8', timeout: 20_000});
  const version = run('--version');
  assert.equal(version.status, 0, version.stderr);
  assert.ok(version.stdout.includes(manifest.guest.indexSha256));
  assert.ok(version.stdout.includes(manifest.guest.rootSha256));
  assert.equal(run('--help').status, 0);
  assert.equal(run('--preview').status, 1); // no pre-existing preview flag/alias
  assert.equal(existsSync(join(bundle, 'ricebox-stage-shell')), false);
  const shell = join(bundle, 'payload/modules/ricebox/distribution/starter/shell.js');
  assert.doesNotMatch(readFileSync(shell, 'utf8'), /runtime\/root\.js/);
  assert.equal(existsSync(join(bundle, 'payload/modules/ricebox/distribution/runtime/root.js')), false);

  const child = spawn(launch, [config], {env, stdio: 'pipe'});
  const diagnostics = [];
  child.stderr.on('data', line => diagnostics.push(line));
  const outcome = new Promise(resolve => child.once('exit', (code, signal) => resolve({code, signal})));
  try {
    for (let i = 0; i < 400 && !existsSync(opened) && child.exitCode === null; i++) await pause(25);
    assert.ok(existsSync(opened), Buffer.concat(diagnostics).toString('utf8'));
    const url = new URL(readFileSync(opened, 'utf8').trim());
    assert.equal(url.hostname, '127.0.0.1');
    const browser = await chromium.launch({executablePath: browserBinary, headless: true,
      chromiumSandbox: true, timeout: 25_000, args: ['--disable-background-networking'],
      ignoreDefaultArgs: ['--unsafely-disable-devtools-self-xss-warnings','--enable-unsafe-swiftshader']});
    try {
      const session = await browser.newContext({serviceWorkers: 'block'});
      const outsiders = [], responses = [];
      session.on('request', request => { if (new URL(request.url()).origin !== url.origin) outsiders.push(request.url()); });
      session.on('response', response => responses.push([response.url(), response.status()]));
      await session.route('**/*', route => new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
      const page = await session.newPage();
      const receipt = await page.goto(url.href);
      assert.match(receipt.headers()['content-security-policy'], /connect-src 'self'/);
      await expect(page.getByRole('status')).toHaveText('Ready to start a guest.');
      assert.equal(page.workers().length, 0);
      await page.getByRole('button', {name: 'Start a new guest'}).click();
      await expect(page.getByRole('status')).toHaveText('Connected to the guest terminal.', {timeout: 35_000});
      const screen = page.getByRole('region', {name: 'Guest terminal screen'});
      await expect(screen).toHaveAttribute('data-grid', '97x32');
      const input = page.getByRole('textbox', {name: 'Guest terminal input'});
      const nonce = randomBytes(12).toString('hex');
      await input.pressSequentially(`printf '%s' ${nonce} > /tmp/receipt; printf '\\n'; cat /tmp/receipt; printf '\\n'; stty size`);
      await input.press('Enter');
      await expect(screen.getByText(nonce, {exact: true})).toBeVisible({timeout: 10_000});
      await expect(screen.getByText('32 97', {exact: true})).toBeVisible({timeout: 10_000});
      await input.pressSequentially('exit');
      await input.press('Enter');
      await expect(page.getByRole('status')).toHaveAttribute('data-phase', 'closed');
      assert.deepEqual(outsiders, []);
      // A Worker's synchronous requests are not necessarily reported by the
      // page's CDP target. Probe the actual launcher endpoint independently.
      const pack = manifest.files.find(f => f.file.startsWith('guest/packs/') && f.size > 4);
      const partial = await fetch(new URL(pack.file.replace(/^guest\//, 'ricebox/'), url),
        {headers: {Range: 'bytes=1-3'}});
      assert.equal(partial.status, 206);
      assert.equal(partial.headers.get('content-range'), `bytes 1-3/${pack.size}`);
      assert.deepEqual(Buffer.from(await partial.arrayBuffer()),
        readFileSync(join(bundle, 'payload', pack.file)).subarray(1, 4));
      assert.equal(responses.some(([url]) => /runtime\/root\.js/.test(new URL(url).pathname)), false);
      report.browser = browser.version();
      report.receipt = nonce;
      report.localResponses = responses.length;
    } finally { await browser.close(); }
  } finally {
    child.kill('SIGTERM');
    await outcome;
  }
  assert.equal(readFileSync(configuration, 'utf8'), configBytes);
  assert.equal(readFileSync(join(config, 'owner.txt'), 'utf8'), 'this host file was not granted to the guest\n');
  rmSync(opened);
  const bad = {...pin, webrootSha256: '0'.repeat(64)};
  writeFileSync(configuration, JSON.stringify({guest: bad, terminal: geo}));
  const pinFailure = run(config);
  assert.equal(pinFailure.status, 1);
  assert.match(pinFailure.stderr, /does not match the bundled guest pins/);
  assert.equal(existsSync(opened), false);
  writeFileSync(configuration, configBytes);

  const target = join(bundle, 'payload/guest/webroot.json');
  renameSync(target, target + '.good');
  const absent = run(config);
  assert.equal(absent.status, 1);
  assert.match(absent.stderr, /Missing or non-regular packaged asset: guest\/webroot.json/);
  assert.equal(existsSync(opened), false);
  writeFileSync(target, 'corrupt\n');
  const corrupt = run(config);
  assert.equal(corrupt.status, 1);
  assert.match(corrupt.stderr, /Corrupt packaged asset: guest\/webroot.json/);
  assert.equal(existsSync(opened), false);
  renameSync(target + '.good', target);
  const manifestFile = join(bundle, 'payload/manifest.json');
  const index = JSON.parse(readFileSync(join(bundle, 'payload/guest', `index-${manifest.guest.indexSha256}.json`), 'utf8'));
  const lastPack = 'guest/packs/' + index.packs.at(-1).name;
  const late = join(bundle, 'payload', lastPack);
  const original = readFileSync(late);
  const changed = Buffer.from(original);
  changed[changed.length - 1] ^= 1;
  writeFileSync(late, changed);
  const packFailure = run(config);
  assert.equal(packFailure.status, 1, packFailure.stderr);
  assert.match(packFailure.stderr, /wrong digest for packs\//);
  assert.equal(existsSync(opened), false);
  writeFileSync(late, original);

  const blob = manifest.files.find(item => item.file.startsWith('guest/blobs/'));
  assert.ok(blob);
  const blobPath = join(bundle, 'payload', blob.file);
  const storedBlob = readFileSync(blobPath);
  const alteredBlob = Buffer.from(storedBlob);
  alteredBlob[alteredBlob.length - 1] ^= 1;
  writeFileSync(blobPath, alteredBlob);
  const blobFailure = run(config);
  assert.equal(blobFailure.status, 1, blobFailure.stderr);
  assert.match(blobFailure.stderr, /wrong digest for blobs\//);
  assert.equal(existsSync(opened), false);
  writeFileSync(blobPath, storedBlob);
  const inventory = {...manifest, files: manifest.files.filter(item => item.file !== lastPack)};
  assert.equal(inventory.files.length, manifest.files.length - 1);
  writeFileSync(manifestFile, JSON.stringify(inventory));
  const inventoryFailure = run(config);
  assert.equal(inventoryFailure.status, 1, inventoryFailure.stderr);
  assert.match(inventoryFailure.stderr, /inconsistent packaged bulk inventory/);
  assert.equal(existsSync(opened), false);
  assert.deepEqual(networkInterfaces().lo.map(addr => addr.address).sort(), ['127.0.0.1', '::1']);
  console.log(JSON.stringify({...report, payload: manifest.guest.indexSha256, missingAssetBlocked: true,
    corruptAssetBlocked: true, corruptLastPackBlocked: true, corruptBlobBlocked: true, missingPackPinBlocked: true, wrongPinBlocked: true, externalRequests: 0, nodeOnConsumerPath: false}));
} finally { rmSync(work, {recursive: true, force: true}); }
