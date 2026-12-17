import assert from 'node:assert/strict';
import {test} from 'node:test';
import {existsSync} from 'node:fs';
import {references} from './imports.ts';
import {HOST_IMAGE_READER, HOST_WASM_IMAGE, RICEBOX_PLATFORM_ENTRY, RICEBOX_UNITS, SODS_SYSTEM_ENTRY, SODS_USER_ABI, SODS_USERSPACE_ENTRY,
  SODS_USERSPACE_SOURCE, SODS_USERSPACE_TYPES, TSLINUX_ENTRY, TSLINUX_FILES_ENTRY, TSLINUX_FILE_COMMANDS_ENTRY,
  UNITS, check, dependencyViolations, entryViolations, reaches, unitOf} from './units.ts';

test('every file of code is one unit\'s, or a test, a script or something made (scripts/units.ts)', () => {
  assert.deepEqual(check().homeless, []);
});

test('every unit follows the dependency table without exceptions', () => {
  assert.deepEqual(check().crossings, []);
});

test('the hosted Remote depends on shared contracts, not product adapters', () => {
  const server = 'why/shipto/remote/serve/fixture.ts';
  assert.equal(unitOf(server)?.name, 'remote');
  for (const name of ['connection', 'inbox', 'lifecycle', 'news', 'passkeys.desktop', 'plan', 'policy', 'servers', 'settings']) {
    assert.equal(unitOf(`why/shipto/${name}.ts`)?.name, 'app');
  }
  assert.deepEqual(dependencyViolations([[server, "import {SCOPES} from '../../../api/ssh-scope.ts';"]]), []);
  assert.equal(unitOf('why/api/review-lines.ts')?.name, 'remote-contracts');
  assert.deepEqual(dependencyViolations([[server, "import {markBasis} from '../../../api/review-lines.ts';"]]), []);
  assert.deepEqual(dependencyViolations([['why/api/review-lines.ts', "import type {FileDiff} from '../repo/history.ts';"]]),
    [['remote-contracts', 'app', 'why/api/review-lines.ts']]);
  assert.deepEqual(dependencyViolations([[server, "import pins from '../../desktop-releases.json' with {type: 'json'};"]]), []);
  assert.deepEqual(dependencyViolations([[server, "import {api} from '../../connection.ts';"]]), [['remote', 'app', server]]);
  assert.deepEqual(dependencyViolations([['why/api/ssh-scope.ts', "import {core} from './host.ts';"]]),
    [['remote-contracts', 'app', 'why/api/ssh-scope.ts']]);
  const build = 'why/build/fetch-root.ts';
  assert.deepEqual(dependencyViolations([[build, "import {pinnedRoots} from '../shipto/release-pins.ts';"]]), []);
  assert.deepEqual(dependencyViolations([[build, "import {pinnedRoots} from '../shipto/remote/ship/releases.ts';"]]),
    [['app', 'remote', build]]);
  const app = 'why/app/vite.config.ts';
  assert.deepEqual(dependencyViolations([[app, "import './testing/remote.ts';"]]), [['app', 'why-test-support', app]]);
});

test('the distribution owns native and web execution; Why owns its product adapters', () => {
  const unit = (name: string) => UNITS.find((u) => u.name === name)!;
  assert.deepEqual(unit('muk').holds, ['ricebox/muk']);
  for (const f of ['src/bundle.rs', 'src/run.rs', 'src/held.rs', 'src/unpack.rs', 'terminal/src/main.rs', 'runtime/worker.ts', 'runtime/pretranslate.ts', 'runtime/startup-programs.ts', 'runtime/directory-tree.ts']) {
    const path = `ricebox/distribution/${f}`;
    assert.ok(existsSync(new URL(`../${path}`, import.meta.url)), path);
    assert.equal(unitOf(path)?.name, 'ricebox');
  }
  for (const f of ['start.rs', 'running.rs', 'writes.rs', 'userland.ts']) assert.equal(unitOf(`why/prompt/${f}`)?.name, 'app');
  assert.equal(unitOf('why/api/indexeddb.ts')?.name, 'app');
  assert.equal(unitOf('why/ssh/host.ts')?.name, 'app');
  assert.equal(unitOf('why/device/storage/free.rs')?.name, 'app');
});

test('the static starter composes the distribution and terminal without a reverse dependency', () => {
  const core = 'ricebox/distribution/runtime/root.ts';
  const adapter = 'ricebox/distribution/starter/shell.ts';
  const presenter = 'ricebox/everyday/terminal/vt.ts';
  for (const file of ['plan.ts', 'shell.ts', 'stage.ts']) {
    assert.equal(unitOf('ricebox/distribution/starter/' + file)?.name, 'starter');
  }
  assert.equal(unitOf(core)?.name, 'ricebox');
  assert.equal(unitOf(presenter)?.name, 'everyday');
  assert.deepEqual(dependencyViolations([
    [adapter, "import '../runtime/root.ts'; import '../../everyday/terminal/vt.ts';"],
  ]), []);
  assert.deepEqual(dependencyViolations([
    [core, "import '../starter/shell.ts'; import '../../everyday/terminal/vt.ts';"],
    [presenter, "import '../../distribution/starter/shell.ts';"],
  ]), [
    ['ricebox', 'starter', core],
    ['ricebox', 'everyday', core],
    ['everyday', 'starter', presenter],
  ]);
  assert.deepEqual(entryViolations([[core, "import '../starter/shell.ts';"]]), [[core, adapter]]);
});

test('Muk and Sods have no internal dependency on one another', () => {
  const unit = (name: string) => UNITS.find((u) => u.name === name)!;
  assert.ok(!unit('muk').takes.includes('sods'));
  assert.ok(!unit('sods').takes.includes('muk'));
  assert.deepEqual(check().crossings.filter(([from, to]) =>
    (from === 'muk' && to === 'sods') || (from === 'sods' && to === 'muk')), []);
});

test('muk is a command and sods is imported only through its public entries', () => {
  const unit = (name: string) => UNITS.find((u) => u.name === name)!;
  assert.deepEqual(reaches(), []);
  assert.deepEqual(unit('muk').entries, []);
  assert.deepEqual(unit('sods').entries, [...['translate', 'targets'].map((name) => `ricebox/sods/runtime/${name}.ts`), ...SODS_USER_ABI, SODS_USERSPACE_SOURCE, SODS_USERSPACE_TYPES, SODS_USERSPACE_ENTRY, SODS_SYSTEM_ENTRY]);
  // (what reads an image's layers is the distribution's, not the machine's: muk holds no TypeScript that runs)
  assert.equal(unitOf('ricebox/distribution/format/mount.ts')?.name, 'ricebox');
  assert.equal(unitOf('ricebox/sods/src/cache.rs')?.name, 'sods');
});

test('entry checks follow the owner, even outside module/ and under another unit', () => {
  for (const prefix of ['module', 'foundation']) {
    const parent = UNITS.find(unit => unit.name === 'ricebox')!;
    const sods = UNITS.find(unit => unit.name === 'sods')!;
    const units = [
      {...parent, holds: [prefix]},
      {...sods, holds: [`${prefix}/sods`], entries: [`${prefix}/sods/api.ts`]},
    ];
    assert.deepEqual(entryViolations([
      [`${prefix}/caller.ts`, "export {internal} from './sods/private.ts';"],
      [`${prefix}/consumer.ts`, "import('./sods/api.ts');"],
      [`${prefix}/sods/api.ts`, "export {internal} from './private.ts';"],
      ['scripts/check.ts', `import('../${prefix}/sods/private.ts');`],
    ], units), [
      [`${prefix}/caller.ts`, `${prefix}/sods/private.ts`],
      ['scripts/check.ts', `${prefix}/sods/private.ts`],
    ]);
  }
});

test('the table is one: each name once, each path held by one unit, each unit taken from is in it', () => {
  const names = UNITS.map((u) => u.name), paths = UNITS.flatMap((u) => u.holds);
  assert.equal(new Set(names).size, names.length);
  assert.equal(new Set(paths).size, paths.length);
  for (const u of UNITS) for (const t of u.takes) assert.ok(names.includes(t), `${u.name} takes ${t}`);
  // A unit's folder is its own; the longest path decides where one unit holds part of another's folder (the hosted Remote inside Why).
  assert.equal(unitOf('ricebox/sods/runtime/translation/translator.ts')?.name, 'sods');
  assert.equal(unitOf('ricebox/tslinux/kernel/process.ts')?.name, 'tslinux');
  assert.equal(unitOf('ricebox/distribution/build/package-database.ts')?.name, 'ricebox');
});

test('platform hosts can be used by Ricebox and TSLinux without reaching back', () => {
  const root = 'ricebox/distribution/runtime/root.ts';
  assert.equal(unitOf(RICEBOX_PLATFORM_ENTRY)?.name, 'platform');
  assert.deepEqual(UNITS.find(unit => unit.name === 'platform')?.entries, [RICEBOX_PLATFORM_ENTRY, HOST_IMAGE_READER, HOST_WASM_IMAGE]);
  assert.deepEqual(dependencyViolations([[root, "import '../../host/platform.ts'"], [TSLINUX_ENTRY, "import '../host/platform.ts'"]]), []);
  assert.deepEqual(dependencyViolations([[root, "import '../../host/wasm-image.ts'"],
    ['ricebox/tslinux/kernel/process.ts', "import '../../host/wasm-image.ts'"]]), []);
  assert.deepEqual(entryViolations([['ricebox/tslinux/kernel/process.ts', "import '../../sods/runtime/translation/share.ts'"]]),
    [['ricebox/tslinux/kernel/process.ts', 'ricebox/sods/runtime/translation/share.ts']]);
  assert.deepEqual(dependencyViolations([[RICEBOX_PLATFORM_ENTRY, "import '../tslinux/index.ts'"]]),
    [['platform', 'tslinux', RICEBOX_PLATFORM_ENTRY]]);
});

test('Ricebox can be used without the Why product', () => {
  for (const unit of UNITS.filter(u => RICEBOX_UNITS.includes(u.name))) {
    assert.ok(unit.holds.every(path => path.startsWith('ricebox/')), unit.name);
    assert.deepEqual(unit.takes.filter(name => !RICEBOX_UNITS.includes(name)), [], unit.name);
  }
  assert.deepEqual(check().crossings.filter(([from, to]) => RICEBOX_UNITS.includes(from) && !RICEBOX_UNITS.includes(to)), []);
  assert.deepEqual(UNITS.find(unit => unit.name === 'muk')?.takes, ['toolchain']);
});


test('ownership sees side-effect imports, Worker entry points and unresolved module sources', () => {
  const server = 'why/shipto/remote/serve/fixture.ts';
  for (const source of [
    "import '../../connection.ts';",
    "const worker = new Worker(new URL('../../connection.ts?worker', import.meta.url));",
  ]) assert.deepEqual(dependencyViolations([[server, source]]), [['remote', 'app', server]]);
  assert.deepEqual(dependencyViolations([[server, 'const path = "../client.ts"; void import(path);']]),
    [['remote', '<computed or escaped module reference>', server]]);
  assert.deepEqual(references("new Worker(new URL(import.meta.url), {workerData});"), []);
  assert.deepEqual(references('`waiting for the new Worker`'), []);
});

test('kernel-less Linux owns its execution, and Sods cannot import it back', () => {
  const unit = UNITS.find(u => u.name === 'tslinux')!;
  const sods = 'ricebox/sods/runtime/translate.ts', adapter = 'ricebox/distribution/runtime/guest-worker.ts';
  assert.deepEqual(unit.entries, [TSLINUX_ENTRY, TSLINUX_FILES_ENTRY, TSLINUX_FILE_COMMANDS_ENTRY]);
  const original='ricebox/distribution/runtime/packed-file.ts';
  assert.deepEqual(entryViolations([[original,"import '../../tslinux/files.ts'; import '../../tslinux/file-commands.ts';"]]),[]);
  assert.deepEqual(entryViolations([[TSLINUX_FILE_COMMANDS_ENTRY,"import '../sods/src/sdk/userspace.ts';"]]),[]);
  assert.deepEqual(entryViolations([[TSLINUX_FILE_COMMANDS_ENTRY,"import '../sods/src/sdk/image.ts';"]]),
    [[TSLINUX_FILE_COMMANDS_ENTRY,'ricebox/sods/src/sdk/image.ts']]);
  assert.deepEqual(entryViolations([[original,"import '../../tslinux/kernel/exec/source.ts';"]]),
    [[original,'ricebox/tslinux/kernel/exec/source.ts']]);
  assert.deepEqual(unit.takes, ['platform', 'sods']);
  const formerOwner = new URL('../ricebox/sods/runtime/', import.meta.url);
  assert.ok(!existsSync(new URL('linux.ts', formerOwner)));
  assert.ok(!existsSync(new URL('linux/', formerOwner)));
  assert.deepEqual(dependencyViolations([[sods, "import '../../tslinux/index.ts';"]]), [['sods', 'tslinux', sods]]);
  assert.deepEqual(entryViolations([[adapter, "import '../../tslinux/kernel/process.ts';"]]),
    [[adapter, 'ricebox/tslinux/kernel/process.ts']]);
  assert.deepEqual(dependencyViolations([[TSLINUX_ENTRY, "import '../distribution/format/mount.ts';"]]),
    [['tslinux', 'ricebox', TSLINUX_ENTRY]]);
});

test('the real system has separate execution and release surfaces; Prompt owns its guest supervisor', () => {
  const starter = 'ricebox/distribution/starter/stage.ts';
  const launch = 'ricebox/distribution/runtime/prompt-system-session.ts';
  const deploy = 'ricebox/distribution/deployment/assets.ts';
  const parser = 'ricebox/sods/system/artifact.mjs';
  assert.equal(unitOf('ricebox/prompt/guest/init.c')?.name, 'prompt');
  assert.deepEqual(UNITS.find(u => u.name === 'prompt')?.takes, []);
  assert.deepEqual(dependencyViolations([
    [deploy, "import '../format/system-release.ts';"],
    [launch, "import '../../sods/system/index.mjs';"],
    [starter, "import '../../sods/system/release.mjs';"],
  ]), [['starter', 'sods', starter]]);
  assert.deepEqual(entryViolations([
    [deploy, "import '../format/system-release.ts';"],
    [launch, "import '../../sods/system/index.mjs';"],
    [launch, "import '../../sods/system/artifact.mjs';"],
  ]), [[launch, parser]]);
});
