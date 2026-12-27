// Qualify the stock translated Windows app, not a browser build with a mocked IPC adapter.
// node why/test/desktop/webview2.ts PATH/why-desktop.exe [NEW-EVIDENCE-DIRECTORY]
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync} from 'node:fs';
import {arch, release, tmpdir} from 'node:os';
import {basename, dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {chromium, expect, type Browser, type Page} from '@playwright/test';
import {App} from '../app/app.ts';
import {connectWebView2, type CdpTrace} from './webview2-cdp.ts';

if (process.platform !== 'win32' || arch() !== 'x64' || !/^amd64$/i.test(process.env.PROCESSOR_ARCHITEW6432 || process.env.PROCESSOR_ARCHITECTURE || '')) throw new Error('Requires actual Windows x64 and WebView2; no browser fallback');
if (!process.argv[2] || (process.argv[4] !== undefined && process.argv[4] !== '--linked-medium'))
  throw new Error('usage: node why/test/desktop/webview2.ts PATH/why-desktop.exe [NEW-EVIDENCE-DIRECTORY] [--linked-medium]');
const linkedMedium = process.argv[4] === '--linked-medium';
if (linkedMedium && (process.env.GITHUB_ACTIONS !== 'true' || process.env.RUNNER_ENVIRONMENT !== 'github-hosted'))
  throw new Error('The linked medium A/B control is for an isolated GitHub-hosted runner only');
const built = resolve(process.argv[2]), sidecar = join(dirname(built), 'why.exe');
const dir = mkdtempSync(join(tmpdir(), 'why-webview2-')), home = join(dir, 'home');
const appDir = join(dir, 'app'), exe = join(appDir, basename(built));
const system32 = join(process.env.SystemRoot ?? 'C:\\Windows', 'System32');
const powershell = join(system32, 'WindowsPowerShell', 'v1.0', 'powershell.exe');
const launcher = fileURLToPath(new URL('./start-stock-webview.ps1', import.meta.url));
const evidence = process.argv[3] ? resolve(process.argv[3]) : join(dir, 'evidence');
mkdirSync(evidence); // Never mix this run with an old receipt.
const token = () => randomBytes(12).toString('hex');
const repo = 'webview-' + token(), saved = 'saved-' + token(), live = 'live-' + token(), cookie = token();
const readme = join(home, 'repos', repo, 'README.md'), origin = 'https://tauri.localhost';
const completed: string[] = [], hosts: unknown[] = [], failures = new Set<string>(), indexes = new Set<string>();
const cdp: (CdpTrace & {launch: string; listeners?: unknown})[] = [];
const facts: Record<string, unknown> = {passed: false, system: `Windows ${release()} ${arch()}`, checkout: process.env.GITHUB_SHA ?? null,
  repo, completed, hosts, cdp};
if (linkedMedium) facts.diagnosticOnly = true;
const done = (name: string) => { completed.push(name); console.log('PASS ' + name); };
const digest = (file: string) => createHash('sha256').update(readFileSync(file)).digest('hex');
type Launch = {runnerIntegrity?: string; desktopIntegrity?: string; desktopPid?: number; tokenComparison?: string; error?: string};
function launchFacts(file: string): Launch | null {
  try { return JSON.parse(readFileSync(file, 'utf8')) as Launch; }
  catch (err) { if ((err as NodeJS.ErrnoException).code === 'ENOENT') return null; throw err; }
}
function diskText() {
  try { return readFileSync(readme, 'utf8'); }
  catch (err) { if ((err as NodeJS.ErrnoException).code === 'ENOENT') return null; throw err; }
}

/** How the script of the Workers that the guest's Worker makes loads from the page, and from a Worker. */
async function workerFacts(page: Page, guest: string | undefined) {
  if (!guest) return 'no guest Worker started';
  const nested = await page.evaluate(async url => {
    const name = /cpu-[\w-]+\.js/.exec(await (await fetch(url)).text())?.[0];
    return name && new URL(name, url).href;
  }, guest);
  if (!nested) return 'no nested Worker named in ' + guest;
  const load = async (url: string) => {
    const tried = async (what: () => Promise<unknown>) => { try { return await what(); } catch (err) { return String(err); } };
    const start = (script: string) => new Promise(answer => {
      const w = new Worker(script, {type: 'module'});
      const end = (said: unknown) => { w.terminate(); answer(said); };
      w.onerror = e => end({error: e.constructor.name, message: e.message ?? null});
      setTimeout(() => end('no error in 5 s'), 5000);
    });
    const blob = (text: string) => URL.createObjectURL(new Blob([text], {type: 'text/javascript'}));
    return {isolated: crossOriginIsolated,
      fetched: await tried(async () => { const r = await fetch(url); return {status: r.status, headers: [...r.headers].filter(([k]) => k !== 'content-security-policy'), bytes: (await r.text()).length}; }),
      started: await tried(() => start(url)), blob: await tried(() => start(blob(''))),
      importedByBlob: await tried(() => start(blob('import ' + JSON.stringify(url))))};
  };
  const within = <T>(work: Promise<T>) => Promise.race([work.catch(String), new Promise(r => setTimeout(() => r('no answer in 20 s'), 20_000))]);
  return {guest, nested, page: await within(page.evaluate(load, nested)),
    workers: await Promise.all(page.workers().map(async w => ({url: w.url(), facts: await within(w.evaluate(load, nested))})))};
}

async function stockWindow(name: string, check: (app: App) => Promise<void>) {
  const profile = join(dir, name);
  const launch = join(evidence, name + '-launch.json');
  mkdirSync(profile);
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^(WHY_|WEBVIEW2_)/i.test(key)));
  const child = spawn(powershell, ['-NoLogo', '-NoProfile', '-NonInteractive', '-File', launcher, '-Exe', exe, '-Facts', launch,
    ...(linkedMedium ? ['-LinkedMedium'] : [])], {cwd: dir, stdio: 'inherit', env: {...env,
    WHY_HOME: home, WHY_REPOS: join(home, 'repos'), WHY_KEYRING: 'off', WHY_LANG: 'en',
    WEBVIEW2_USER_DATA_FOLDER: profile, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-address=127.0.0.1 --remote-debugging-port=0 --lang=en-US'}});
  let launchError: Error | undefined, closed = false, browser: Browser | undefined, page: Page | undefined;
  child.on('error', err => { launchError = err; });
  child.once('close', () => { closed = true; });
  const seen = {workers: new Set<string>(), console: [] as string[]};
  const trace: typeof cdp[number] = {launch: name, attempts: 0, stages: []};
  cdp.push(trace);
  try {
    const stopped = () => launchError?.message ?? (closed || child.exitCode !== null || child.signalCode !== null
      ? 'desktop launcher exited: ' + (child.exitCode ?? child.signalCode) : null);
    try {
      browser = await connectWebView2(profile, trace, stopped, (url, timeout) => chromium.connectOverCDP(url, {timeout}));
    } catch (err) {
      // Diagnose only the port the private profile announced. Do not connect to a different interface or PID.
      if (trace.port !== undefined) {
        try {
          const cmd = `ConvertTo-Json -Compress -InputObject @(Get-NetTCPConnection -State Listen -LocalPort ${trace.port} -ErrorAction SilentlyContinue | Select-Object LocalAddress, OwningProcess)`;
          trace.listeners = JSON.parse(execFileSync(powershell, ['-NoProfile', '-NonInteractive', '-Command', cmd],
            {encoding: 'utf8', timeout: 5000}));
        } catch { trace.listeners = 'listener query unavailable'; }
      }
      throw new Error(name + ': ' + (err instanceof Error ? err.message : String(err)) +
        '; desktop ' + (stopped() ?? 'still alive') + '; launch: ' + JSON.stringify(launchFacts(launch)));
    }
    const started = launchFacts(launch);
    assert.equal(started?.desktopIntegrity, 'S-1-16-8192', 'stock process must run at medium integrity');
    if (linkedMedium) assert.equal(started?.tokenComparison, 'verified-uac-linked-medium');
    const desktopPid = started?.desktopPid;
    assert.ok(Number.isSafeInteger(desktopPid) && desktopPid! > 0, 'own stock process PID');
    const window = () => browser!.contexts().flatMap(c => c.pages()).find(p => p.url().startsWith(origin + '/'));
    await expect.poll(() => Boolean(window()), {timeout: 30_000, message: name + ': stock Tauri window'}).toBe(true);
    page = window()!;
    page.on('worker', w => seen.workers.add(w.url()));
    page.on('console', m => { if (m.type() === 'error' || m.type() === 'warning') seen.console.push(m.text().slice(0, 500)); });
    const actual = await page.evaluate(async () => ({
      ua: navigator.userAgent, origin: location.origin, webview: !!Reflect.get(globalThis, 'chrome')?.webview,
      native: (await Reflect.get(globalThis, '__TAURI_INTERNALS__').invoke('root_native')).native,
    }));
    assert.equal(actual.origin, origin);
    assert.equal(actual.webview, true, 'Microsoft WebView2 interface');
    assert.equal(actual.native, false, 'actual native IPC selects translated execution on Windows');
    hosts.push({launch: name, ...started, webview2Version: browser.version(), ...actual});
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
    execFileSync(powershell, ['-NoProfile', '-NonInteractive', '-Command',
      `if (!(Get-Process -Id ${desktopPid} -ErrorAction Stop).CloseMainWindow()) { exit 1 }`], {timeout: 10_000});
    await expect.poll(() => closed, {timeout: 15_000, message: name + ': original desktop process exited'}).toBe(true);
    assert.equal(child.exitCode, 0, name + ': desktop exit code');
  } catch (err) {
    await page?.screenshot({path: join(evidence, name + '.png'), timeout: 4000}).catch(() => {});
    if (page) facts.console = seen.console;
    if (page) facts.workers = await workerFacts(page, [...seen.workers].find(u => /\/worker-(?!threads-)[\w-]+\.js$/.test(u))).catch(String);
    throw err;
  } finally {
    if (!closed && child.pid && child.exitCode === null) {
      // Stop only the test-owned launcher and its children, not other WebView2 hosts.
      try { execFileSync(join(system32, 'taskkill.exe'), ['/PID', String(child.pid), '/T', '/F'], {timeout: 5_000}); }
      catch { child.kill(); }
    }
    await browser?.close().catch(() => {});
  }
}

try {
  // The executable and sidecar, not the checkout name alone, identify what actually ran.
  // A build tree need not be writable by the now-standard account.
  mkdirSync(appDir);
  const placedSidecar = join(appDir, 'why.exe');
  copyFileSync(built, exe);
  copyFileSync(sidecar, placedSidecar);
  facts.executables = {desktop: digest(exe), sidecar: digest(placedSidecar)};
  assert.deepEqual(facts.executables, {desktop: digest(built), sidecar: digest(sidecar)}, 'unchanged copies of the stock binaries');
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
