import {readFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import type {BrowserContext, Page} from '@playwright/test';
import {expect, test} from './fixtures.ts';
import type {App} from './app.ts';
import {aotObjects} from '../../../ricebox/distribution/format/aot-frames.ts';
import {stagedRootIndex, WEBROOT_MANIFEST} from './paths.ts';

type Message = {type: string; worker: number; kept: boolean; message?: string; generation?: string; translator: boolean; root: boolean; muk: boolean; executables?: number; executableList: boolean; rehearse: boolean};
type Recorded = {inbox: Message[]; outbox: Message[]; publishedChecks: string[]};
const source = 'int aot_probe(void) { return 42; }';
const command = "cd /tmp; printf '%s\\n' '" + source +
  "' > probe.c; LC_ALL=C SOURCE_DATE_EPOCH=1700000000 gcc -O2 -std=c17 -frandom-seed=aot-clean -c probe.c -o probe.o; " +
  "rc=$?; if test -f probe.o; then printf 'PROBE_SHA_'; sha256sum probe.o; fi; printf 'PROBE_DONE_%d\\n' \"$rc\"";
const log = (page: Page) => page.evaluate(() => (globalThis as typeof globalThis & {aotRecord: Recorded}).aotRecord);
const webroot = dirname(WEBROOT_MANIFEST);
const published = stagedRootIndex()?.execution;
const assembler = published?.programs.find(program => program.path === '/usr/bin/as');
const asObject = () => {
  if (!assembler) throw new Error('Published test root has no assembler inventory entry');
  return aotObjects(assembler.wasm)[0]!.path;
};

test.skip(!published, 'Run with the produced published webroot');
test.use({storageState: async ({helloC}, use) => { await use(helloC); },
  ...(process.env.CHROME ? {launchOptions: {executablePath: process.env.CHROME, args: ['--no-sandbox', '--disable-dev-shm-usage']}} : {})});

async function watch(context: BrowserContext) {
  await context.addInitScript(() => {
    const inbox = [] as Message[], outbox = [] as Message[], publishedChecks: string[] = [], observers = new WeakMap<Worker, number>();
    (globalThis as typeof globalThis & {aotRecord: Recorded}).aotRecord = {inbox, outbox, publishedChecks};
    let sequence = 0;
    const msg = (value: {type: string; message?: string; generation?: string; executables?: unknown[];}, worker: number) =>
      ({type: value.type, worker, kept: Object.hasOwn(value, 'kept'), message: value.message, generation: value.generation,
        translator: Object.hasOwn(value, 'translator'), root: Object.hasOwn(value, 'root'), muk: Object.hasOwn(value, 'muk'),
        rehearse: Object.hasOwn(value, 'rehearse'), executableList: Object.hasOwn(value, 'executables'), executables: value.executables?.length});
    const old = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function(value: unknown, opts?: Transferable[] | StructuredSerializeOptions) {
      let worker = observers.get(this);
      if (worker === undefined) {
        worker = ++sequence;
        observers.set(this, worker);
        this.addEventListener('message', ({data}) => {
          if (data && typeof data.type === 'string') inbox.push(msg(data, worker!));
        });
      }
      if (value && typeof value === 'object') {
        if ('type' in value && typeof value.type === 'string') outbox.push(msg(value as {type: string}, worker));
        const published = 'published' in value ? value.published : null;
        if (published && typeof published === 'object' && 'sha256' in published && typeof published.sha256 === 'string')
          publishedChecks.push(published.sha256);
      }
      return Reflect.apply(old, this, opts ? [value, opts] : [value]);
    };
  });
}

async function requirePrompt(app: App, resident = false) {
  const f = app.forge;
  await f.openPrompt();
  await f.promptBox.press('Alt+1');
  if (resident) await expect.poll(async () => (await log(app.page)).outbox.some(m => m.type === 'ready'), {timeout: 35_000}).toBe(true);
  await f.promptBox.press(' ');
  await f.promptBox.press('Backspace');
  const phase = /hello \$|Failed to start|Exited with code|jump to untranslated code/;
  await expect(f.prompt).toContainText(phase, {timeout: 45_000});
  expect(await f.prompt.textContent()).toMatch(/hello \$/);
}

test('resident published Forge sends no preparation payload and builds a GCC object', async ({app}) => {
  test.setTimeout(180_000);
  await watch(app.page.context());
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app, true);
  await app.forge.run(command);
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^PROBE_DONE_0$/m, {timeout: 110_000});
  const expected = process.env.NATIVE_PRODUCT_OBJECT_SHA;
  if (expected) await expect(out).toContainText(new RegExp('^PROBE_SHA_'+expected+'\\s+probe\\.o$', 'm'));
  else await expect(out).toContainText(/^PROBE_SHA_[a-f0-9]{64}\s+probe\.o$/m);
  const records = await log(app.page), starts = records.outbox.filter(x => x.type === 'start');
  expect(starts).toHaveLength(1);
  const ready = records.outbox.find(m => m.type === 'ready' && m.worker === starts[0].worker);
  expect(ready).toMatchObject({translator: true, root: true, muk: true, rehearse: false, kept: false});
  expect(starts[0]).toMatchObject({generation: ready!.generation, translator: false, root: false, muk: false, executableList: false, kept: false});
  expect(records.outbox.filter(x => x.type === 'kept' || x.type === 'executables' || x.type === 'hot')).toHaveLength(0);
  for (const {path, wasm} of published!.programs) {
    if ((path === '/usr/bin/bash' || path === '/usr/bin/busybox') && !('framing' in wasm))
      expect(records.publishedChecks.filter(sha => sha === wasm.sha256), path).toHaveLength(1);
  }
  console.log('resident ingress:', JSON.stringify({ready, start: starts[0]}));
});

test('published startup rejects corrupt Bash before submitting the worker start', async ({app}) => {
  test.setTimeout(105_000);
  const bash = published?.programs.find(program => program.path === '/usr/bin/bash');
  expect(bash, 'the release inventory names Bash').toBeDefined();
  const asset = aotObjects(bash!.wasm)[0]!.path, bytes = Buffer.from(readFileSync(join(webroot, asset)));
  bytes[bytes.length - 1] ^= 1;
  let demanded = 0;
  await watch(app.page.context());
  await app.page.context().route('**/' + asset, route => {
    demanded++;
    return route.fulfill({status: 200, body: bytes});
  });
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await app.forge.openPrompt();
  await app.forge.promptBox.press('Alt+1');
  await app.forge.promptBox.press(' ');
  await expect(app.forge.prompt).toContainText('Failed to start', {timeout: 60_000});
  await expect(app.forge.prompt).toContainText(/Content mismatch|failed verification/i);
  expect(demanded).toBeGreaterThan(0);
  expect((await log(app.page)).outbox.filter(message => message.type === 'start')).toHaveLength(0);
});

test('published Forge Prompt refuses missing assembler Wasm and sends no object', async ({app}) => {
  test.setTimeout(180_000);
  await watch(app.page.context());
  let blocked = 0;
  await app.page.context().route('**/' + asObject(), route => {
    blocked++;
    return route.fulfill({status: 404, body: 'fixture missing assembler Wasm'});
  });
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run(command);
  await expect.poll(async () => (await log(app.page)).inbox.find(x => x.type === 'error')?.message,
    {timeout: 110_000}).toMatch(/could not load deployed Wasm for \/usr\/bin\/as/);
  expect(blocked).toBeGreaterThanOrEqual(1);
  const text = await app.forge.prompt.innerText();
  expect(text).not.toMatch(/^PROBE_SHA_[a-f0-9]{64}/m);
  expect((await log(app.page)).outbox.filter(x => x.type === 'start').at(-1)?.kept).toBe(false);
});

test('published canonical assembler alias fails closed on a corrupted body', async ({app}) => {
  test.setTimeout(130_000);
  await watch(app.page.context());
  const bytes = Buffer.from(readFileSync(join(webroot, asObject())));
  bytes[bytes.length - 1] ^= 1;
  let intercepted = 0;
  await app.page.context().route('**/' + asObject(), route => {
    intercepted++;
    return route.fulfill({status: 200, body: bytes});
  });
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run("ln -s /usr/bin/as ./as-alias; ./as-alias --version; printf 'AS_ALIAS_COMPLETED\\n'");
  await expect.poll(async () => (await log(app.page)).inbox.find(m => m.type === 'error')?.message,
    {timeout: 85_000}).toMatch(/could not load deployed Wasm for \/usr\/bin\/as/);
  expect(intercepted).toBeGreaterThan(0);
  expect(await app.forge.prompt.textContent()).not.toMatch(/^AS_ALIAS_COMPLETED$/m);
});

test('published Forge links and runs GCC outputs in the same workspace', async ({app}) => {
  test.setTimeout(130_000);
  await watch(app.page.context());
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  const build = "printf '%s\\n' 'int main(void) { return 37; }' > release-probe.c; " +
    "LC_ALL=C SOURCE_DATE_EPOCH=1700000000 gcc -static -O2 -std=c17 -frandom-seed=aot-clean release-probe.c -o a.out; " +
    "rc=$?; printf 'RELEASE_LINK_%d\\n' \"$rc\"; if test -f a.out; then printf 'RELEASE_ELF_'; sha256sum a.out; fi";
  await app.forge.run(build);
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^RELEASE_LINK_0$/m, {timeout: 85_000});
  const expected = process.env.NATIVE_PRODUCT_ELF_SHA ?? '[a-f0-9]{64}';
  await expect(out).toContainText(new RegExp('^RELEASE_ELF_' + expected + '\\s+a\\.out$', 'm'));
  await app.forge.run("./a.out; printf 'RELEASE_RUN_%d\\n' \"$?\"");
  await expect(out).toContainText(/^RELEASE_RUN_\d+$/m, {timeout: 25_000});
  const text = await out.textContent();
  console.log('generated executable observed:', text?.split('\n').filter(line => line.startsWith('RELEASE_') || /cannot execute binary/i.test(line)).join('\n'));
  expect(text).toMatch(/^RELEASE_RUN_37$/m);
  await app.forge.run("mkdir -p obj; mv a.out obj/program; cd obj; chmod -x program; ./program; printf 'MODE_%d\\n' \"$?\"; chmod +x program; ./program; printf 'MOVED_%d\\n' \"$?\"");
  await expect(out).toContainText(/^MODE_126$/m, {timeout: 25_000});
  await expect(out).toContainText(/^MOVED_37$/m, {timeout: 25_000});
  await app.forge.run("printf X | dd of=program bs=1 seek=0 count=1 conv=notrunc 2>/dev/null; ./program; printf 'CHANGED_%d\\n' \"$?\"; printf '\\177' | dd of=program bs=1 seek=0 count=1 conv=notrunc 2>/dev/null; ./program; printf 'RESTORED_%d\\n' \"$?\"");
  await expect(out).toContainText(/^CHANGED_126$/m, {timeout: 25_000});
  await expect(out).toContainText(/^RESTORED_37$/m, {timeout: 25_000});
  await app.forge.run("cd ..; LC_ALL=C SOURCE_DATE_EPOCH=1700000000 gcc -O2 -std=c17 -frandom-seed=aot-clean release-probe.c -o default.out; printf 'DEFAULT_LINK_%d\\n' \"$?\"; printf 'DEFAULT_ELF_'; sha256sum default.out; ./default.out; printf 'DEFAULT_RUN_%d\\n' \"$?\"");
  await expect(out).toContainText(/^DEFAULT_LINK_0$/m, {timeout: 25_000});
  const defaultSha = process.env.NATIVE_PRODUCT_DEFAULT_SHA ?? '[a-f0-9]{64}';
  await expect(out).toContainText(new RegExp('^DEFAULT_ELF_' + defaultSha + '\\s+default\\.out$', 'm'));
  await expect(out).toContainText(/^DEFAULT_RUN_37$/m, {timeout: 25_000});
  await app.forge.run("printf 'via-make: release-probe.c\\n\\tgcc -O2 -std=c17 -o via-make release-probe.c\\n' > Makefile; make -s; printf 'MAKE_LINK_%d\\n' \"$?\"; ./via-make; printf 'MAKE_RUN_%d\\n' \"$?\"");
  await expect(out).toContainText(/^MAKE_LINK_0$/m, {timeout: 25_000});
  await expect(out).toContainText(/^MAKE_RUN_37$/m, {timeout: 25_000});
  await app.forge.run("cp /usr/bin/as ./copy-as; chmod +x copy-as; ./copy-as --version; printf 'SOURCE_COPY_%d\\n' \"$?\"");
  await expect(out).toContainText(/^SOURCE_COPY_126$/m, {timeout: 25_000});
  console.log('generated mutation/origin:', (await out.textContent())?.split('\n').filter(line => /^(MODE|MOVED|CHANGED|RESTORED|SOURCE_COPY|DEFAULT|MAKE)_/.test(line)).join('\n'));
  const all = await log(app.page);
  expect(all.outbox.filter(m => m.type === 'start')).toHaveLength(1);
  expect(all.outbox.filter(m => m.type === 'kept' || m.type === 'hot' || m.type === 'executables')).toHaveLength(0);
});

test('published Forge can compile and run an optimized floating-point program', async ({app}) => {
  test.setTimeout(130_000);
  await watch(app.page.context());
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  // This goes through GCC cc1's split PIC switch rather than only trivial integer code.
  const input = '#include <stdio.h>\nint main(void) { double d = 7.3 * 12; printf("%g\\n", d); return 0; }';
  await app.forge.run(
    "printf '%s\\n' '" + input + "' > floating.c; LC_ALL=C gcc -O2 -Wall floating.c -o floating; " +
    "printf 'FLOAT_LINK_%d\\n' \"$?\"; test -x floating && ./floating; printf 'FLOAT_RUN_%d\\n' \"$?\"");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^FLOAT_RUN_\d+$/m, {timeout: 85_000});
  expect(await out.textContent()).toMatch(/^FLOAT_LINK_0\n87\.6\nFLOAT_RUN_0$/m);
});

test('published Forge runs its own private temporary GCC output', async ({app}) => {
  test.setTimeout(130_000);
  await watch(app.page.context());
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run("cd /tmp && printf '%s\\n' 'int main(void){return 37;}' > scratch.c && " +
    "cc -O2 -c scratch.c -o scratch.o && gcc scratch.o -o scratch && (./scratch; printf 'TMP_RUN_%d\\n' \"$?\"); " +
    "test -f scratch.o && printf 'TMP_OBJECT_OK\\n'");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^TMP_OBJECT_OK$/m, {timeout: 85_000});
  await expect(out).toContainText(/^TMP_RUN_37$/m);
  expect((await log(app.page)).outbox.filter(m => m.type === 'kept' || m.type === 'hot' || m.type === 'executables')).toHaveLength(0);
});

test('published Forge can round-trip a ZIP and start OpenSSH without a network connection', async ({app}) => {
  test.setTimeout(130_000);
  await watch(app.page.context());
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  // These command-line switches read relocated tables whose bases were hoisted into callee-saved registers.
  await app.forge.run(
    "printf 'zip-payload\\n' > archive-input; zip -q probe.zip archive-input && unzip -p probe.zip archive-input; " +
    "printf 'ZIP_STATUS_%d\\n' \"$?\"; ssh -V; printf 'SSH_STATUS_%d\\n' \"$?\"");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^SSH_STATUS_\d+$/m, {timeout: 85_000});
  const text = await out.textContent();
  expect(text).toMatch(/^zip-payload\nZIP_STATUS_0$/m);
  expect(text).toMatch(/^OpenSSH_[\d.]+[^\n]*\nSSH_STATUS_0$/m);
});
