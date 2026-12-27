import assert from 'node:assert/strict';
import {references} from './imports.ts';
import test from 'node:test';
import {readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {ROOTS, allowed, runtimeSources, violations} from './runtime-boundaries.ts';
import {SODS_MACHINE_ENTRY, SODS_USERSPACE_SOURCE, STAGED_WORKER_CLIENT, TSLINUX_FILE_COMMANDS_ENTRY} from './units.ts';

test('runtime module boundaries hold in the actual source tree', () => {
  const sources = runtimeSources(fileURLToPath(new URL('..', import.meta.url)));
  for (const root of ROOTS) assert.ok(Object.keys(sources).some(path => path.startsWith(root + '/')), `no runtime sources checked in ${root}`);
  assert.deepEqual(violations(sources), []);
  // Prove that this is checking repository content, not only the parser's synthetic examples.
  const file = 'ricebox/distribution/runtime/root.ts';
  assert.equal(typeof sources[file], 'string');
  assert.deepEqual(violations({...sources, [file]: sources[file] + '\nimport type {Product} from "../../../why/api/host.ts";'}),
    [file + ' -> ../../../why/api/host.ts']);
});

test('type imports, re-exports, dynamic imports and worker source URLs are dependencies', () => {
  assert.deepEqual(references(`
    import type {A} from './a.ts';
    export type {B} from './b.ts';
    import './side.ts';
    const c = import('./c.ts');
    type D = import('./d.ts').D;
    const worker = new Worker(new URL('./worker.ts', import.meta.url));
    // import './not-code.ts';
    /* export {X} from './also-not-code.ts'; */
    const words = "import './not-an-import.ts'";
    export function example(from: string) { return from; }
    export type Example = {from: string};
  `), ['./a.ts', './b.ts', './side.ts', './c.ts', './d.ts', './worker.ts']);
});

test('runtime cannot reach products, build tools, tests or private sods internals', () => {
  for (const target of ['../../../why/api/host.ts', '../../../shipto/client.ts', '../build/distribution.ts', './test/helper.ts', '../../otter/catalog/artifacts.ts', '../../tslinux/kernel/fs.ts', '../../sods/src/sdk/engine.ts', 'node:fs', 'why', 'https://example.com/code.js']) {
    assert.equal(allowed('ricebox/distribution/runtime/root.ts', target), false, target);
  }
  assert.equal(allowed('ricebox/tslinux/files.ts', '../distribution/runtime/root.ts'), false);
  assert.equal(allowed('why/api/indexeddb.ts', '../../ricebox/tslinux/files.ts'), false);
  assert.equal(allowed('why/api/indexeddb.ts', './worker.ts'), false);
  assert.equal(allowed('why/api/indexeddb.ts', 'node:fs'), false);
  assert.equal(allowed('ricebox/cowboy/host/wire.ts', '../../sods/src/sdk/index.ts'), true);
  assert.equal(allowed('ricebox/cowboy/host/wire.ts', '../../tslinux/files.ts'), false);
  assert.equal(allowed('ricebox/distribution/runtime/guest/machine.ts', '../../../sods/src/sdk/index.ts'), true);
  assert.equal(allowed('ricebox/distribution/format/machine.ts', '../../sods/src/sdk/index.ts'), false);
  assert.equal(allowed('ricebox/tslinux/files.ts', '../sods/src/sdk/index.ts'), false);
  assert.equal(allowed('ricebox/distribution/runtime/packed-file.ts','../../tslinux/files.ts'),true);
  assert.equal(allowed('ricebox/distribution/runtime/packed-file.ts','../../tslinux/kernel/exec/source.ts'),false);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts','../../tslinux/files.ts'),false);
});

test('computed imports cannot bypass the allowlist; Node facilities stay in the host adapter', () => {
  for (const source of ['import(name)', 'import("./a" + name)', 'import(`./${name}.ts`)', 'require(name)']) {
    assert.ok(violations({'ricebox/distribution/runtime/root.ts': source}).length, source);
  }
  assert.equal(allowed('ricebox/host/platform.ts', 'node:worker_threads'), true);
  assert.equal(allowed('ricebox/tslinux/files.ts', 'node:worker_threads'), false);
  assert.equal(allowed('ricebox/host/platform.ts', 'node:child_process'), false);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts', '../../host/platform.ts'), true);
  assert.equal(allowed('ricebox/distribution/format/manifest.ts', '../../host/platform.ts'), false);
  assert.equal(allowed('ricebox/host/platform.ts', '../tslinux/files.ts'), false);
});

test('bundler worker queries and computed worker sources cannot hide a forbidden dependency', () => {
  const from = 'ricebox/distribution/runtime/root.ts';
  for (const source of [
    "new Worker(new URL('../../../why/api/worker.ts?worker', import.meta.url))",
    "import Worker from '../../../why/api/worker.ts?worker'",
    "const entry = new URL('../../../why/api/worker.ts?url', import.meta.url)",
    'new Worker(entry)',
    'new SharedWorker(new URL(name, import.meta.url))',
    "import.meta.glob('../../../why/**/*.ts')",
    '`result: ${import("../../../why/api/host.ts")}`',
  ]) assert.ok(violations({[from]: source}).length, source);
  assert.deepEqual(violations({[from]: "new Worker(new URL('./worker.ts', import.meta.url))"}), []);
});

test('distribution format is below execution, without host or product capabilities', () => {
  const format='ricebox/distribution/format/manifest.ts';
  for (const target of ['../runtime/root.ts','../build/distribution.ts','../../tslinux/files.ts','node:fs']) assert.equal(allowed(format,target),false,target);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts','../format/manifest.ts'),true);
  assert.equal(allowed('ricebox/distribution/format/mount.ts','./pack.ts'),true);
});

test('deployment is independent of composition and integrations',()=>{
  const assets='ricebox/distribution/deployment/assets.ts';
  for(const target of ['../build/prepare.ts','../integrations/vite.ts','../runtime/root.ts','../../tslinux/files.ts','node:child_process']) assert.equal(allowed(assets,target),false,target);
  assert.equal(allowed(assets,'../format/manifest.ts'),true);
  assert.equal(allowed(assets,'node:fs'),true);
  assert.equal(allowed('ricebox/distribution/integrations/vite.ts','../deployment/assets.ts'),true);
  assert.equal(allowed('ricebox/distribution/integrations/vite.ts','../build/prepare.ts'),true);
  assert.equal(allowed('ricebox/distribution/build/prepare.ts','../integrations/vite.ts'),false);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts','../deployment/assets.ts'),false);
  // What starts a guest in Node takes the page's guest machine; the command beside it, the machine of this tree.
  assert.equal(allowed('ricebox/distribution/deployment/guest.ts','../runtime/guest/machine.ts'),true);
  assert.equal(allowed('ricebox/distribution/deployment/guest.ts','../build/machine.ts'),false);
  assert.equal(allowed('ricebox/distribution/deployment/run.ts','../build/machine.ts'),true);
  assert.equal(allowed(assets,'../build/machine.ts'),false);
});

test('Node readers cannot depend on execution or deployment orchestration',()=>{
  const reader='ricebox/distribution/host/node/tar.ts';
  for(const target of ['../../runtime/root.ts','../../deployment/local.ts','../../build/prepare.ts','../../../tslinux/files.ts']) assert.equal(allowed(reader,target),false,target);
  assert.equal(allowed(reader,'../../format/inventory.ts'),true);
  assert.equal(allowed('ricebox/distribution/deployment/local.ts','../host/node/hash.ts'),true);
  assert.equal(allowed('ricebox/distribution/format/inventory.ts','../host/node/hash.ts'),false);
});


test('verification consumes production contracts without becoming a production dependency',()=>{
  const programs='ricebox/distribution/verification/programs.ts';
  for(const target of ['../runtime/guest-box.ts','../deployment/guest.ts','../build/machine.ts','../../sods/src/sdk/tree.ts','node:child_process']) assert.equal(allowed(programs,target),true,target);
  for(const target of ['../build/distribution.ts','../../tslinux/kernel/fs.ts','../../../why/api/host.ts','node:net']) assert.equal(allowed(programs,target),false,target);
  for(const from of ['runtime/root.ts','format/manifest.ts','deployment/local.ts','build/prepare.ts','integrations/vite.ts']) assert.equal(allowed('ricebox/distribution/'+from,'../verification/programs.ts'),false,from);
  assert.equal(allowed('ricebox/distribution/verification/language-cases.ts','node:child_process'),false);
});


test('compression workers use only their declared host facilities',()=>{
  assert.equal(allowed('ricebox/distribution/build/prepare.ts','../../tslinux/files.ts'),false);
  assert.equal(allowed('ricebox/distribution/build/compress.worker.ts','node:zlib'),true);
  assert.equal(allowed('ricebox/distribution/build/compress.worker.ts','node:fs'),false);
  assert.deepEqual(violations({'ricebox/distribution/build/compression-pool.ts':"new Worker(new URL('./compress.worker.ts', import.meta.url))"}),[]);
});

test('release inventory verification owns filesystem access without granting it to distribution or runtime', () => {
  const inventory = 'ricebox/distribution/verification/inventory.ts';
  for (const target of ['node:fs', 'node:path', '../deployment/local.ts', '../host/node/tar.ts', '../format/inventory.ts']) {
    assert.equal(allowed(inventory, target), true, target);
  }
  for (const from of ['ricebox/distribution/runtime/root.ts', 'ricebox/distribution/format/inventory.ts']) {
    assert.equal(allowed(from, '../verification/inventory.ts'), false);
  }
  assert.equal(allowed(inventory, 'node:child_process'), false);
});

test('the npm script may use the shared emitter, but it is not a runtime dependency', () => {
  const helper = '../../toolchain/package-typescript.ts';
  assert.equal(allowed('ricebox/distribution/build/npm.ts', helper), true);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts', helper), false);
});

test('the system overlay takes the machine and its format, and its page the one built Worker of its site', () => {
  const runtime = 'ricebox/distribution/runtime/console/session.ts', deploy = 'ricebox/distribution/deployment/assets.ts';
  assert.equal(allowed(runtime, '../../../sods/src/sdk/index.ts'), true);
  assert.equal(allowed(runtime, '../../../sods/src/sdk/devices.ts'), false);
  assert.equal(allowed(deploy, '../format/system-release.ts'), true);
  assert.equal(allowed('ricebox/distribution/format/system-release.ts', '../../sods/src/sdk/index.ts'), false);
  assert.equal(allowed(deploy, '../../sods/src/sdk/index.ts'), false);
  assert.equal(allowed(SODS_MACHINE_ENTRY, 'node:fs'), false);
  assert.equal(allowed(SODS_MACHINE_ENTRY, '../../../distribution/runtime/console/session.ts'), false);
  assert.equal(allowed('ricebox/distribution/runtime/console/console.worker.ts', 'esbuild'), false);
  const client = readFileSync(new URL('../' + STAGED_WORKER_CLIENT, import.meta.url), 'utf8');
  assert.deepEqual(client.match(/new Worker\([^;]*;/g), ["new Worker(new URL(systemWorkerPath, site), {type: 'module'});"]);
  assert.deepEqual(violations({[STAGED_WORKER_CLIENT]: client}), []);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts', '<computed worker source>'), false);
});

test('the real static file owner uses the authored Sods entry, outside the default Worker', () => {
  const fileProcess = 'ricebox/tslinux/file-process.ts', packed = 'ricebox/distribution/runtime/packed-file.ts';
  const paths = [packed, 'ricebox/tslinux/files.ts', TSLINUX_FILE_COMMANDS_ENTRY, fileProcess, SODS_USERSPACE_SOURCE];
  const live = Object.fromEntries(paths.map(path => [path, readFileSync(new URL('../' + path, import.meta.url), 'utf8')]));
  assert.deepEqual(violations(live), []);
  const sdk = '../sods/src/sdk/userspace.ts', adapter = '../../tslinux/file-commands.ts';
  assert.ok(references(live[packed]!).includes(adapter));
  assert.ok(references(live[TSLINUX_FILE_COMMANDS_ENTRY]!).includes(sdk));
  assert.equal(allowed(TSLINUX_FILE_COMMANDS_ENTRY, sdk), true);
  assert.equal(allowed(fileProcess, sdk), false);
  assert.match(live[fileProcess]!, /import type \{Syscall, UserStop\} from '\.\.\/sods\/userspace\.d\.mts'/);
  for (const owner of [fileProcess, TSLINUX_FILE_COMMANDS_ENTRY]) {
    assert.equal(allowed(owner, '../sods/userspace.mjs'), false);
    for (const leaf of ['engine', 'image', 'index', 'launch', 'mapped'])
      assert.equal(allowed(owner, '../sods/src/sdk/' + leaf + '.ts'), false);
  }
  assert.equal(allowed('ricebox/tslinux/files.ts', './file-commands.ts'), false);
  for (const [caller, up] of [['ricebox/distribution/runtime/root.ts', ''], ['ricebox/distribution/runtime/guest/guest.worker.ts', '../']] as const) {
    assert.equal(allowed(caller, up + adapter), false);
    assert.equal(allowed(caller, (up || './') + 'packed-file.ts'), false);
    assert.equal(allowed(caller, up + '../../sods/src/sdk/userspace.ts'), false);
  }
  for (const leaf of ['image','index','launch','mapped','user-stop','userspace'])
    assert.equal(allowed(fileProcess, '../sods/src/' + leaf + '.mjs'), false);
  assert.equal(allowed('ricebox/distribution/runtime/root.ts', '../../sods/userspace.mjs'),false);
});


test('mapped CPU access uses the same exact public userspace path, not its private implementation', () => {
  assert.equal(allowed('ricebox/tslinux/mapped-files.ts','../sods/userspace.mjs'),true);
  assert.equal(allowed('ricebox/tslinux/mapped-files.ts','../sods/src/mapped.mjs'),false);
  assert.equal(allowed(SODS_USERSPACE_SOURCE,'./mapped.ts'),true);
  assert.equal(allowed(SODS_USERSPACE_SOURCE,'./other.ts'),false);
  assert.equal(allowed('ricebox/tslinux/mapped-files.ts','../sods/src/sdk/mapped.ts'),false);
});
