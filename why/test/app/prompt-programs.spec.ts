import {readFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {readMachine} from '../../../ricebox/distribution/format/machine.ts';
import {expect, test} from './fixtures.ts';
import type {App} from './app.ts';
import {stagedRootIndex, WEBROOT_MANIFEST} from './paths.ts';

// Programs of the root at work in a repo's Prompt: a compiler and what it makes, archives, a program that needs no
// network; and a file of the release that does not come, or comes changed. @slow, as the Prompt's other tests.

const source = 'int probe(void) { return 42; }';
const command = "cd /tmp; printf '%s\\n' '" + source +
  "' > probe.c; LC_ALL=C SOURCE_DATE_EPOCH=1700000000 gcc -O2 -std=c17 -frandom-seed=clean -c probe.c -o probe.o; " +
  "rc=$?; if test -f probe.o; then printf 'PROBE_SHA_'; sha256sum probe.o; fi; printf 'PROBE_DONE_%d\\n' \"$rc\"";
const webroot = dirname(WEBROOT_MANIFEST);
const index = stagedRootIndex();
const assembler = () => {
  const file = index?.files.find(file => file.path === '/usr/bin/as');
  if (!file) throw new Error('the staged root has no assembler');
  return file;
};
/** The machine's kernel: in the index of a root released with one, else beside it. */
const kernel = () => readMachine(index?.machine ?? JSON.parse(readFileSync(join(webroot, 'machine.json'), 'utf8'))).kernel.path;

test.skip(!process.env.SELFTEST_SLOW, '@slow: SELFTEST_SLOW=1 runs it');
test.skip(!index, 'Run with a staged webroot');
test.use({storageState: async ({helloC}, use) => { await use(helloC); }});

async function requirePrompt(app: App) {
  const f = app.forge;
  await f.openPrompt();
  await f.promptBox.press('Alt+1');

  await f.promptBox.press(' ');
  await f.promptBox.press('Backspace');
  const phase = /hello \$|Failed to start|Exited with code/;
  await expect(f.prompt).toContainText(phase, {timeout: 45_000});
  expect(await f.prompt.textContent()).toMatch(/hello \$/);
}

test('a repo\'s Prompt builds an object with GCC', async ({app}) => {
  test.setTimeout(180_000);
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run(command);
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^PROBE_DONE_0$/m, {timeout: 110_000});
  await expect(out).toContainText(/^PROBE_SHA_[a-f0-9]{64}\s+probe\.o$/m);
});

test('a changed kernel is refused before anything runs', async ({app}) => {
  test.setTimeout(105_000);
  const bytes = Buffer.from(readFileSync(join(webroot, kernel())));
  bytes[bytes.length - 1] ^= 1;
  let demanded = 0;
  await app.page.context().route('**/' + kernel(), route => {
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
  expect(demanded).toBeGreaterThan(0);
  await expect(app.forge.prompt).not.toContainText('hello $');
});

for (const [what, answer] of [
  ['missing', () => ({status: 404, body: 'not here'})],
  ['changed', (bytes: Buffer) => { bytes[bytes.length >> 1] ^= 1; return {status: 206, body: bytes}; }],
] as const) test(`an assembler that comes ${what} does not run, and the shell goes on`, async ({app}) => {
  test.setTimeout(130_000);
  const {pack, at, len} = assembler(), name = index!.packs[pack]!.name;
  let intercepted = 0;
  await app.page.context().route('**/packs/' + name, route => {
    const range = /^bytes=(\d+)-(\d+)$/.exec(route.request().headers().range ?? '');
    if (!range || Number(range[1]) >= at + len || Number(range[2]) < at) return route.continue();
    intercepted++;
    const [from, to] = [Number(range[1]), Number(range[2])];
    const size = readFileSync(join(webroot, 'packs', name)).length;
    return route.fulfill({...answer(Buffer.from(readFileSync(join(webroot, 'packs', name)).subarray(from, to + 1))),
      headers: {'content-range': `bytes ${from}-${to}/${size}`}});
  });
  await app.page.reload();
  await app.settled();
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run("ln -s /usr/bin/as ./as-alias; ./as-alias --version; printf 'AS_%d\\n' \"$?\"");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^AS_[1-9]\d*$/m, {timeout: 85_000});
  expect(intercepted).toBeGreaterThan(0);
  expect(await out.textContent()).not.toContain('GNU assembler');
  await app.forge.run("printf 'STILL_%d\\n' \"$((6 * 7))\"");
  await expect(out).toContainText(/^STILL_42$/m, {timeout: 25_000});
});

test('a Prompt links and runs GCC outputs in the same workspace', async ({app}) => {
  test.setTimeout(130_000);
  await app.newRepo.openInForge();
  await requirePrompt(app);
  const build = "printf '%s\\n' 'int main(void) { return 37; }' > release-probe.c; " +
    "LC_ALL=C SOURCE_DATE_EPOCH=1700000000 gcc -static -O2 -std=c17 -frandom-seed=clean release-probe.c -o a.out; " +
    "rc=$?; printf 'RELEASE_LINK_%d\\n' \"$rc\"; if test -f a.out; then printf 'RELEASE_ELF_'; sha256sum a.out; fi";
  await app.forge.run(build);
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^RELEASE_LINK_0$/m, {timeout: 85_000});
  const expected = '[a-f0-9]{64}';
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
  await app.forge.run("cd ..; LC_ALL=C SOURCE_DATE_EPOCH=1700000000 gcc -O2 -std=c17 -frandom-seed=clean release-probe.c -o default.out; printf 'DEFAULT_LINK_%d\\n' \"$?\"; printf 'DEFAULT_ELF_'; sha256sum default.out; ./default.out; printf 'DEFAULT_RUN_%d\\n' \"$?\"");
  await expect(out).toContainText(/^DEFAULT_LINK_0$/m, {timeout: 25_000});
  const defaultSha = '[a-f0-9]{64}';
  await expect(out).toContainText(new RegExp('^DEFAULT_ELF_' + defaultSha + '\\s+default\\.out$', 'm'));
  await expect(out).toContainText(/^DEFAULT_RUN_37$/m, {timeout: 25_000});
  await app.forge.run("printf 'via-make: release-probe.c\\n\\tgcc -O2 -std=c17 -o via-make release-probe.c\\n' > Makefile; make -s; printf 'MAKE_LINK_%d\\n' \"$?\"; ./via-make; printf 'MAKE_RUN_%d\\n' \"$?\"");
  await expect(out).toContainText(/^MAKE_LINK_0$/m, {timeout: 25_000});
  await expect(out).toContainText(/^MAKE_RUN_37$/m, {timeout: 25_000});
  await app.forge.run("cp /usr/bin/as ./copy-as; chmod +x copy-as; ./copy-as --version; printf 'SOURCE_COPY_%d\\n' \"$?\"");
  await expect(out).toContainText(/^SOURCE_COPY_0$/m, {timeout: 25_000});
  console.log('generated mutation/origin:', (await out.textContent())?.split('\n').filter(line => /^(MODE|MOVED|CHANGED|RESTORED|SOURCE_COPY|DEFAULT|MAKE)_/.test(line)).join('\n'));
});

test('a Prompt can compile and run an optimized floating-point program', async ({app}) => {
  test.setTimeout(130_000);
  await app.newRepo.openInForge();
  await requirePrompt(app);
  const input = '#include <stdio.h>\nint main(void) { double d = 7.3 * 12; printf("%g\\n", d); return 0; }';
  await app.forge.run(
    "printf '%s\\n' '" + input + "' > floating.c; LC_ALL=C gcc -O2 -Wall floating.c -o floating; " +
    "printf 'FLOAT_LINK_%d\\n' \"$?\"; test -x floating && ./floating; printf 'FLOAT_RUN_%d\\n' \"$?\"");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^FLOAT_RUN_\d+$/m, {timeout: 85_000});
  expect(await out.textContent()).toMatch(/^FLOAT_LINK_0\n87\.6\nFLOAT_RUN_0$/m);
});

test('a Prompt runs its own private temporary GCC output', async ({app}) => {
  test.setTimeout(130_000);
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run("cd /tmp && printf '%s\\n' 'int main(void){return 37;}' > scratch.c && " +
    "cc -O2 -c scratch.c -o scratch.o && gcc scratch.o -o scratch && (./scratch; printf 'TMP_RUN_%d\\n' \"$?\"); " +
    "test -f scratch.o && printf 'TMP_OBJECT_OK\\n'");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^TMP_OBJECT_OK$/m, {timeout: 85_000});
  await expect(out).toContainText(/^TMP_RUN_37$/m);
});

test('a Prompt can round-trip a ZIP and start OpenSSH without a network connection', async ({app}) => {
  test.setTimeout(130_000);
  await app.newRepo.openInForge();
  await requirePrompt(app);
  await app.forge.run(
    "printf 'zip-payload\\n' > archive-input; zip -q probe.zip archive-input && unzip -p probe.zip archive-input; " +
    "printf 'ZIP_STATUS_%d\\n' \"$?\"; ssh -V; printf 'SSH_STATUS_%d\\n' \"$?\"");
  const out = app.forge.prompt.locator('.term-out');
  await expect(out).toContainText(/^SSH_STATUS_\d+$/m, {timeout: 85_000});
  const text = await out.textContent();
  expect(text).toMatch(/^zip-payload\nZIP_STATUS_0$/m);
  expect(text).toMatch(/^OpenSSH_[\d.]+[^\n]*\nSSH_STATUS_0$/m);
});
