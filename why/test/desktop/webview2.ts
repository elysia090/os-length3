// Qualify the stock translated Windows app, not a browser build with a mocked IPC adapter.
// node why/test/desktop/webview2.ts PATH/why-desktop.exe [NEW-EVIDENCE-DIRECTORY]
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {mkdirSync, mkdtempSync, readFileSync, writeFileSync} from 'node:fs';
import {arch, release, tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {chromium, expect, type Browser, type Page} from '@playwright/test';
import {App} from '../app/app.ts';

if (process.platform !== 'win32' || arch() !== 'x64' || !/^amd64$/i.test(process.env.PROCESSOR_ARCHITEW6432 || process.env.PROCESSOR_ARCHITECTURE || '')) throw new Error('Requires actual Windows x64 and WebView2; no browser fallback');
if (!process.argv[2]) throw new Error('usage: node why/test/desktop/webview2.ts PATH/why-desktop.exe [NEW-EVIDENCE-DIRECTORY]');
const exe = resolve(process.argv[2]), sidecar = join(dirname(exe), 'why.exe');
const dir = mkdtempSync(join(tmpdir(), 'why-webview2-')), home = join(dir, 'home');
const evidence = process.argv[3] ? resolve(process.argv[3]) : join(dir, 'evidence');
mkdirSync(evidence); // Never mix this run with an old receipt.
const token = () => randomBytes(12).toString('hex');
const repo = 'webview-' + token(), saved = 'saved-' + token(), live = 'live-' + token(), cookie = token();
const readme = join(home, 'repos', repo, 'README.md'), origin = 'https://tauri.localhost';
const completed: string[] = [], hosts: unknown[] = [], failures = new Set<string>(), indexes = new Set<string>();
const facts: Record<string, unknown> = {passed: false, system: `Windows ${release()} ${arch()}`, checkout: process.env.GITHUB_SHA ?? null,
  repo, completed, hosts};
const done = (name: string) => { completed.push(name); console.log('PASS ' + name); };
const digest = (file: string) => createHash('sha256').update(readFileSync(file)).digest('hex');
function diskText() {
  try { return readFileSync(readme, 'utf8'); }
  catch (err) { if ((err as NodeJS.ErrnoException).code === 'ENOENT') return null; throw err; }
}

// Chromium chooses an unoccupied loopback port and writes its browser endpoint in this launch's private profile.
// Do not scan ports or attach to an existing user's Edge/Chrome. Edge WebView2 normally uses the EBWebView subdir.
function endpoint(profile: string) {
  for (const sub of ['EBWebView', '']) {
    let lines: string[];
    try { lines = readFileSync(join(profile, sub, 'DevToolsActivePort'), 'utf8').trim().split(/\r?\n/); }
    catch (err) { if (['ENOENT', 'EBUSY', 'EACCES', 'EPERM'].includes((err as NodeJS.ErrnoException).code ?? '')) continue; throw err; }
    const [port, path] = lines, number = Number(port);
    if (Number.isInteger(number) && number > 0 && number <= 65535 && /^\/devtools\/browser\/[\w-]+$/.test(path ?? '')) {
      return `ws://127.0.0.1:${number}${path}`;
    }
  }
  return null;
}

async function stockWindow(name: string, check: (app: App) => Promise<void>) {
  const profile = join(dir, name);
  mkdirSync(profile);
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^(WHY_|WEBVIEW2_)/i.test(key)));
  const child = spawn(exe, [], {cwd: dir, stdio: 'inherit', env: {...env,
    WHY_HOME: home, WHY_REPOS: join(home, 'repos'), WHY_KEYRING: 'off', WHY_LANG: 'en',
    WEBVIEW2_USER_DATA_FOLDER: profile, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-address=127.0.0.1 --remote-debugging-port=0 --lang=en-US'}});
  let launchError: Error | undefined, closed = false, browser: Browser | undefined, page: Page | undefined;
  child.on('error', err => { launchError = err; });
  child.once('close', () => { closed = true; });
  try {
    let url: string | null = null;
    for (const deadline = Date.now() + 60_000; !(url = endpoint(profile));) {
      if (launchError) throw launchError;
      if (closed || Date.now() >= deadline) throw new Error(name + ': no WebView2 endpoint from the new stock process (exit ' + child.exitCode + ')');
      await delay(150);
    }
    browser = await chromium.connectOverCDP(url, {timeout: 15_000});
    const window = () => browser!.contexts().flatMap(c => c.pages()).find(p => p.url().startsWith(origin + '/'));
    await expect.poll(() => Boolean(window()), {timeout: 30_000, message: name + ': stock Tauri window'}).toBe(true);
    page = window()!;
    const actual = await page.evaluate(async () => ({
      ua: navigator.userAgent, origin: location.origin, webview: !!Reflect.get(globalThis, 'chrome')?.webview,
      native: (await Reflect.get(globalThis, '__TAURI_INTERNALS__').invoke('root_native')).native,
    }));
    assert.equal(actual.origin, origin);
    assert.equal(actual.webview, true, 'Microsoft WebView2 interface');
    assert.equal(actual.native, false, 'actual native IPC selects translated execution on Windows');
    hosts.push({launch: name, desktopPid: child.pid, ...actual});
    page.on('response', r => {
      const u = new URL(r.url());
      if (u.origin === 'https://os.length3.com' && u.pathname.startsWith('/webroot/')) {
        if (!r.ok()) failures.add(r.status() + ' ' + u.origin + u.pathname);
        else if (/\/index-[0-9a-f]{64}\.json$/.test(u.pathname)) indexes.add(u.pathname);
      }
    });
    const app = new App(page);
    await expect(app.main).toHaveAttribute('data-place', /\S/, {timeout: 30_000});
    await app.settled();
    await check(app);
    // Close this window as a user would. Force termination is only cleanup for a failed qualification.
    execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
      `if (!(Get-Process -Id ${child.pid} -ErrorAction Stop).CloseMainWindow()) { exit 1 }`], {timeout: 10_000});
    await expect.poll(() => closed, {timeout: 15_000, message: name + ': original desktop process exited'}).toBe(true);
    assert.equal(child.exitCode, 0, name + ': desktop exit code');
  } catch (err) {
    await page?.screenshot({path: join(evidence, name + '.png'), timeout: 4000}).catch(() => {});
    throw err;
  } finally {
    if (!closed) child.kill();
    await browser?.close().catch(() => {});
  }
}

try {
  // The executable and sidecar, not the checkout name alone, identify what actually ran.
  facts.executables = {desktop: digest(exe), sidecar: digest(sidecar)};
  await stockWindow('save', async app => {
    await app.newRepo.make(repo);
    await app.newRepo.openInForge();
    await app.forge.editFile('README.md', saved + '\n');
    await expect.poll(diskText).toBe(saved + '\n');
    done('Forge save reached the native repo');
  });
  // A separate renderer profile cannot restore the file from the first window's browser storage.
  await stockWindow('reopen', async app => {
    const workers = new Set(app.page.workers().map(w => w.url()));
    app.page.on('worker', w => workers.add(w.url()));
    await app.forge.open(repo);
    await expect(app.forge.editor('README.md')).toHaveValue(saved + '\n');
    done('reopened in a second stock process');
    await app.forge.startPrompt(repo);
    const archive = [...workers].find(raw => { const u = new URL(raw); return u.origin === origin && /^\/assets\/worker-(?!threads-)[\w-]+\.js$/.test(u.pathname); });
    assert.ok(archive, 'stock archive Worker, not indexed or native Prompt');
    const output = app.forge.prompt.locator('.term-out');
    await app.forge.run(`why_probe=${cookie}; printf 'Bash=%s\\n' "$BASH_VERSION"; printf 'read:%s\\n' "$(<README.md)"`);
    await expect.poll(() => output.innerText(), {timeout: 45_000}).toMatch(/^Bash=\d+\.\d+\.\d+\(\d+\)-release\r?$/m);
    await expect.poll(() => output.innerText()).toMatch(new RegExp('^read:' + saved + '\\r?$', 'm'));
    facts.worker = archive;
    done('real translated Bash printed its version and the reopened bytes');
    await app.forge.backFromPrompt();
    await app.forge.editFile('README.md', live + '\n');
    await expect.poll(diskText).toBe(live + '\n');
    await app.forge.run(`printf 'live:%s:%s\\n' "$why_probe" "$(<README.md)"`);
    await expect.poll(() => output.innerText(), {timeout: 45_000}).toMatch(new RegExp('^live:' + cookie + ':' + live + '\\r?$', 'm'));
    done('same Bash received the live Forge edit');
    await app.forge.promptBox.fill('exit 37');
    await app.forge.promptBox.press('Enter');
    await expect(app.forge.prompt.getByText('Exited with code 37', {exact: true})).toBeVisible();
    await expect(app.forge.promptBox).toBeHidden();
    facts.stdout = await output.innerText();
    done('guest exited with status 37');
  });
  facts.passed = true;
} catch (err) {
  facts.error = err instanceof Error ? err.message : String(err);
  throw err;
} finally {
  writeFileSync(join(evidence, 'receipt.json'), JSON.stringify({...facts, indexes: [...indexes], httpErrors: [...failures]}, null, 2) + '\n');
  console.log('WebView2 qualification receipt: ' + evidence);
}
