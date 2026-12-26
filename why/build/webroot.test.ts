// Verify reproducible web layers against a fixture root and test that Why's
// downloader accepts only the artifact covered by its release pin.
import assert from 'node:assert/strict';
import {execFile, execFileSync, spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFileSync, cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {tmpdir} from 'node:os';
import {dirname, join} from 'node:path';
import {after, before, test} from 'node:test';
import {fileURLToPath,pathToFileURL} from 'node:url';
import {pinnedRoots} from '../shipto/release-pins.ts';
import {makeWebroot, standIn} from '../../ricebox/distribution/test/fixtures/distribution.ts';
import type {Index} from '../../ricebox/distribution/format/manifest.ts';

const os = fileURLToPath(new URL('../..', import.meta.url));
const sha = (b: Uint8Array | string) => createHash('sha256').update(b).digest('hex');
const node = (args: string[]) => spawnSync(process.execPath, args, {encoding: 'utf8'});
let work = '', rootFile = '', out = '';

const files = (dir: string) => readdirSync(dir, {recursive: true, encoding: 'utf8'}).filter((f) => statSync(join(dir, f)).isFile()).sort()
  .map((f) => `${f} ${sha(readFileSync(join(dir, f)))}`);

const make = (root: string, dir: string) => { const r = makeWebroot(root, dir, work, ['--name', 'why']); assert.equal(r.status, 0, r.stderr); };

before(() => {
  work = mkdtempSync(join(tmpdir(), 'why-test-'));
  rootFile = standIn(work, '9.9.9');
  out = join(work, 'webroot');
  make(rootFile, out);
});
after(() => rmSync(work, {recursive: true, force: true}));

test('the Why launcher delegates to Ricebox from outside the checkout', () => {
  const tree = join(work, 'checkout with spaces');
  const launcher = join(tree, 'why/build/webroot.sh');
  const distribution = join(tree, 'ricebox/distribution/build/distribution.sh');
  for (const file of [launcher, distribution]) mkdirSync(dirname(file), {recursive: true});
  copyFileSync(join(os, 'why/build/webroot.sh'), launcher);
  writeFileSync(distribution, '#!/bin/sh\nprintf \'%s\\n\' "$@"\n');
  const output = join(work, 'test output');
  const delegated = spawnSync('sh', [launcher, rootFile, output], {cwd: work, encoding: 'utf8'});
  assert.equal(delegated.status, 0, delegated.stderr);
  assert.deepEqual(delegated.stdout.trimEnd().split('\n'), [rootFile, output, '--name', 'why']);
});

test('the Why launcher keeps staging outside public with both app output forms', () => {
  const tree = join(work, 'checkout for application output');
  const launcher = join(tree, 'why/build/webroot.sh');
  const distribution = join(tree, 'ricebox/distribution/build/distribution.sh');
  for (const file of [launcher, distribution]) mkdirSync(dirname(file), {recursive: true});
  const app = join(tree, 'why/app');
  mkdirSync(join(app, 'public'), {recursive: true});
  copyFileSync(join(os, 'why/build/webroot.sh'), launcher);
  writeFileSync(distribution, '#!/bin/sh\nprintf "%s\\n" "$RICEBOX_STAGE_PARENT" "$2"\n');
  for (const output of [[], ['why/app/public/webroot']]) {
    const delegated = spawnSync('sh', [launcher, rootFile, ...output], {cwd: tree, encoding: 'utf8'});
    assert.equal(delegated.status, 0, delegated.stderr);
    assert.deepEqual(delegated.stdout.trimEnd().split('\n'), [realpathSync(app), output[0] ?? join(realpathSync(app), 'public/webroot')]);
  }
});

test('the Why launcher propagates the distributor rejection without publishing', () => {
  const archive = join(work, 'invalid archive.tar.zst');
  writeFileSync(archive, 'not a root archive');
  const output = join(work, 'invalid archive output');
  const tree = join(work, 'archive validation');
  const launcher = join(tree, 'why/build/webroot.sh');
  const distribution = join(tree, 'ricebox/distribution/build/distribution.sh');
  for (const file of [launcher, distribution]) mkdirSync(dirname(file), {recursive: true});
  copyFileSync(join(os, 'why/build/webroot.sh'), launcher);
  writeFileSync(distribution, '#!/bin/sh\nprintf "%s\\n" "ricebox: invalid root" >&2\nexit 7\n');
  const r = spawnSync('sh', [launcher, archive, output], {cwd: work, encoding: 'utf8'});
  assert.equal(r.status, 7);
  assert.match(r.stderr, /ricebox: invalid root/);
  assert.throws(() => statSync(output), /ENOENT/);
});

test('unknown distributor options do not create a web root', () => {
  const invalid = join(work, 'invalid-options');
  const result = makeWebroot(rootFile, invalid, work, ['--unknown', 'value']);
  assert.equal(result.status, 2);
  assert.match(result.stderr, /usage: distribution.ts ROOT OUT/);
  assert.throws(() => statSync(invalid), /ENOENT/);
});

test('the web root is the root: every path, type, mode, link target and sha256', () => {
  const r = node([join(os, 'ricebox/distribution/verification/distribution.ts'), rootFile, out, '--manifests', join(work, 'm')]);
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stdout, /^same: /m);
  const native = readFileSync(join(work, 'm/native.txt'), 'utf8');
  // As why installs a root: no set-id bit from an archive, the sticky bit kept, a hard link the same bytes.
  assert.match(native, /^\/usr\/bin\/su\tfile\t0755\t/m);
  assert.match(native, /^\/tmp\tdir\t1777\t/m);
  assert.match(native, /^\/bin\tlink\t0777\tusr\/bin$/m);
  const line = (p: string) => (native.split('\n').find((l) => l.startsWith(`${p}\t`)) ?? '').split('\t').slice(3).join('\t');
  assert.equal(line('/usr/bin/busybox.same'), line('/usr/bin/busybox'));
  assert.equal(native, readFileSync(join(work, 'm/web.txt'), 'utf8'));
  const about = JSON.parse(readFileSync(join(out, 'webroot.json'), 'utf8'));
  assert.deepEqual([about.name, about.version, about.sha256, about.root.profile], ['why', '9.9.9', /-([0-9a-f]{64})\.tar\.zst$/.exec(rootFile)?.[1], 'development-standard-v1']);
});

test('the same root and machine make the same why, byte for byte', () => {
  const again = join(work, 'again');
  make(rootFile, again);
  assert.deepEqual(files(again), files(out));
});

test('a pack or an index that is not the root is caught', () => {
  const bad = join(work, 'bad');
  cpSync(out, bad, {recursive: true});
  const pack = join(bad, 'packs', readdirSync(join(bad, 'packs'))[0] ?? '');
  const b = readFileSync(pack); b[b.length - 1] ^= 1; writeFileSync(pack, b);
  let r = node([join(os, 'ricebox/distribution/verification/distribution.ts'), rootFile, bad]);
  assert.equal(r.status, 1);
  assert.match(r.stderr + r.stdout, /not the file its table names/);

  rmSync(bad, {recursive: true, force: true});
  cpSync(out, bad, {recursive: true});
  // An index that says another mode, made to look like why's own: the parity reads past the digests and finds it.
  const about = JSON.parse(readFileSync(join(bad, 'webroot.json'), 'utf8'));
  const index: Index = JSON.parse(readFileSync(join(bad, about.index.path), 'utf8'));
  const busybox = index.files.find((f) => f.path === '/usr/bin/busybox');
  assert.ok(busybox);
  busybox.mode = 0o4755;
  const json = Buffer.from(JSON.stringify(index)), sha256 = sha(json), path = `index-${sha256}.json`;
  writeFileSync(join(bad, path), json);
  writeFileSync(join(bad, 'webroot.json'), JSON.stringify({...about, index: {path, sha256, size: json.length}}));
  r = node([join(os, 'ricebox/distribution/verification/distribution.ts'), rootFile, bad]);
  assert.equal(r.status, 1);
  assert.match(r.stdout, /different \(1\):\n {2}\/usr\/bin\/busybox\tfile\t0755/);
});

test('one entry pins why for both: the root, and the index the browser reads it by', () => {
  const rs = join(work, 'root.rs');
  copyFileSync(join(os, 'why/prompt/roots/pins.rs'), rs);
  const r = node([join(os, 'why/build/pin-root.ts'), rootFile, out, '--rs', rs]);
  assert.equal(r.status, 0, r.stderr);
  const pinnedRicebox = readFileSync(rs, 'utf8');
  assert.match(pinnedRicebox, /name: "ricebox"/);
  const pins = pinnedRoots(pinnedRicebox);
  const about = JSON.parse(readFileSync(join(out, 'webroot.json'), 'utf8'));
  // Only the release made is pinned: a device installs the newest pin alone, and the releases before it are deleted.
  assert.equal(pins.length, 1);
  assert.deepEqual([pins[0]?.version, pins[0]?.sha256, pins[0]?.web, pins[0]?.bytes], ['9.9.9', about.sha256, about.index.sha256, statSync(rootFile).size]);
  // Again: nothing changes. Another index for a root pinned with one: refused, never changed.
  assert.match(node([join(os, 'why/build/pin-root.ts'), rootFile, out, '--rs', rs]).stdout, /pinned already/);
  const historical = pinnedRicebox.replace('name: "ricebox"', 'name: "OS Length3 Linux"');
  writeFileSync(rs, historical.replace(`web: "${about.index.sha256}"`, 'web: ""'));
  assert.equal(node([join(os, 'why/build/pin-root.ts'), rootFile, out, '--rs', rs]).status, 0);
  assert.equal(readFileSync(rs, 'utf8'), historical, 'adding a web pin does not rename a historical root');
  const other = join(work, 'other');
  cpSync(out, other, {recursive: true});
  const json = Buffer.concat([readFileSync(join(other, about.index.path)), Buffer.from(' ')]);
  const sha256 = sha(json), path = `index-${sha256}.json`;
  writeFileSync(join(other, path), json);
  writeFileSync(join(other, 'webroot.json'), JSON.stringify({...about, index: {path, sha256, size: json.length}}));
  assert.match(node([join(os, 'why/build/pin-root.ts'), rootFile, other, '--rs', rs]).stderr, /a released index is never changed/);
});

test('the pin writer refuses a native archive inconsistent with its content-addressed name', () => {
  const rs = join(work, 'untouched-pins.rs');
  copyFileSync(join(os, 'why/prompt/roots/pins.rs'), rs);
  const untouched = readFileSync(rs, 'utf8');
  const renamed = join(work, `os-length3-linux-9.9.9-x86_64-${'0'.repeat(64)}.tar.zst`);
  copyFileSync(rootFile, renamed);
  const result = node([join(os, 'why/build/pin-root.ts'), renamed, '--rs', rs]);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /not the digest in its name/);
  assert.equal(readFileSync(rs, 'utf8'), untouched);
});

function copyPromptSources(tree: string) {
  for (const d of ['why/prompt/roots', 'why/build', 'why/shipto', 'why/app/public', 'ricebox/distribution/runtime', 'ricebox/distribution/build']) mkdirSync(join(tree, d), {recursive: true});
  // Run the downloader in a minimal checkout with its real import closure.
  for (const f of ['why/prompt/roots/pins.rs', 'why/build/fetch-webroot.ts', 'ricebox/distribution/host/node/tar.ts', 'ricebox/distribution/host/node/hash.ts', 'ricebox/distribution/format/inventory.ts', 'ricebox/distribution/format/manifest.ts', 'why/shipto/release-pins.ts', 'why/shipto/desktop-releases.json',
    'ricebox/distribution/format/machine.ts', 'ricebox/distribution/format/pack.ts', 'ricebox/distribution/build/publish-tree.ts']) {
    mkdirSync(dirname(join(tree,f)),{recursive:true});
    copyFileSync(join(os,f),join(tree,f));
  }
}

test('release downloader fixture includes the archive reader dependency closure',()=>{
  const tree=join(work,'reader-closure');
  copyPromptSources(tree);
  const result=node(['--input-type=module','-e',`const reader=await import(${JSON.stringify(pathToFileURL(join(tree,'ricebox/distribution/host/node/tar.ts')).href)}); if(typeof reader.tarMembers!=='function') throw Error('missing reader');`]);
  assert.equal(result.status,0,result.stderr);
});

test('a Node-only build takes why from its release only at the pin, and refuses anything else', async () => {
  // A tree as fetch-webroot.ts reads it: the pins, newest 9.9.9, and the scripts; and a release that has why's tar.
  const tree = join(work, 'repo');
  copyPromptSources(tree);
  assert.equal(node([join(os, 'why/build/pin-root.ts'), rootFile, out, '--rs', join(tree, 'why/prompt/roots/pins.rs')]).status, 0);

  const tarOf = (dir: string) => execFileSync('tar', ['-C', dir, '--sort=name', '--mtime=@0', '--owner=0', '--group=0', '--numeric-owner', '--format=pax', '-cf', '-', '.'], {maxBuffer: 1 << 28});
  let tar = tarOf(out);
  let sums: string | null = null;
  let name = 'os-length3-linux-9.9.9-webroot.tar';
  // The release's download links, as GitHub serves a public release's files.
  const server = createServer((req, res) => {
    if (req.url === '/os-length3-linux-v9.9.9/SHA256SUMS') return res.end(`${sums ?? sha(tar)}  ${name}\n`);
    if (req.url === `/os-length3-linux-v9.9.9/${name}`) return res.end(tar);
    res.statusCode = 404; res.end();
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', () => r()));
  const at = server.address();
  const port = typeof at === 'object' && at ? at.port : 0;
  // Run in a child the server here can answer (spawnSync would hold this process, and the server, still).
  const go = (...args: string[]) => new Promise<{status: number; stdout: string; stderr: string}>((resolve) => {
    const env = {...process.env, WHY_RELEASES: `http://127.0.0.1:${port}`};
    execFile(process.execPath, [...args, join(tree, 'why/build/fetch-webroot.ts')], {env}, (e, stdout, stderr) =>
      resolve({status: e ? (typeof e.code === 'number' ? e.code : 1) : 0, stdout, stderr}));
  });
  try {
    let r = await go();
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual(files(join(tree, 'why/app/public/webroot')), files(out));

    const installed = join(tree, 'why/app/public/webroot');
    const failedRename = join(work, 'publication-failure.mjs');
    writeFileSync(failedRename, `
import fs from 'node:fs';
import {syncBuiltinESMExports} from 'node:module';
const rename = fs.renameSync;
fs.renameSync = (source, target) => {
  if (target === ${JSON.stringify(installed)} && !source.endsWith('/previous')) {
    throw Object.assign(new Error('injected publication failure'), {code: 'EIO'});
  }
  return rename(source, target);
};
syncBuiltinESMExports();
`);
    r = await go('--import', failedRename);
    assert.notEqual(r.status, 0);
    assert.match(r.stderr, /injected publication failure/);
    assert.deepEqual(files(installed), files(out), 'failed installation keeps the previous verified release');
    assert.equal(readdirSync(join(tree, 'why/app')).some(name => name.startsWith('.webroot-') || name.startsWith('.ricebox-recovery-')), false);

    const wrongIndex = join(work, 'wrong-index-size');
    cpSync(out, wrongIndex, {recursive: true});
    const indexInfo = join(wrongIndex, 'webroot.json'), wrongAbout = JSON.parse(readFileSync(indexInfo, 'utf8'));
    writeFileSync(indexInfo, JSON.stringify({...wrongAbout, index: {...wrongAbout.index, size: wrongAbout.index.size + 1}}));
    tar = tarOf(wrongIndex);
    r = await go();
    assert.notEqual(r.status, 0);
    assert.match(r.stderr, /not the index this tree pins/);
    assert.deepEqual(files(join(tree, 'why/app/public/webroot')), files(out));


    // A root released before its index had a machine: what it was run with then, and the box's maker beside it, are
    // left behind; its index and packs are taken as they are.
    const before = join(work, 'before-machines');
    cpSync(out, before, {recursive: true});
    const aboutBefore = JSON.parse(readFileSync(join(before, 'webroot.json'), 'utf8'));
    const {machine: _, ...bare} = JSON.parse(readFileSync(join(before, aboutBefore.index.path), 'utf8'));
    const bareJson = Buffer.from(JSON.stringify(bare)), bareSha = sha(bareJson), barePath = `index-${bareSha}.json`;
    rmSync(join(before, aboutBefore.index.path));
    writeFileSync(join(before, barePath), bareJson);
    writeFileSync(join(before, 'webroot.json'), JSON.stringify({...aboutBefore, index: {path: barePath, sha256: bareSha, size: bareJson.length}}));
    writeFileSync(join(before, 'muk.json'), '{}');
    const pins = join(tree, 'why/prompt/roots/pins.rs'), pinned = readFileSync(pins, 'utf8');
    writeFileSync(pins, pinned.replace(aboutBefore.index.sha256, bareSha));
    tar = tarOf(before); r = await go();
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual(files(installed), files(before).filter(line => !/^(blobs\/|muk\.json)/.test(line)));
    writeFileSync(pins, pinned);

    // Each part of the machine is there as the index says it, and nothing is there that it does not name.
    const parts = join(work, 'machine-parts');
    const accepted = files(installed);
    const muk = JSON.parse(readFileSync(join(out, aboutBefore.index.path), 'utf8')).machine.muk;
    for (const [change, said] of [
      [() => rmSync(join(parts, muk.path)), /missing or not the size its index says/],
      [() => writeFileSync(join(parts, muk.path), Buffer.alloc(muk.size + 1)), /missing or not the size its index says/],
      [() => writeFileSync(join(parts, muk.path), Buffer.alloc(muk.size)), /its index says/],
      [() => writeFileSync(join(parts, `blobs/${'0'.repeat(64)}.bin`), 'more'), /which its index does not name/],
    ] as const) {
      rmSync(parts, {recursive: true, force: true});
      cpSync(out, parts, {recursive: true});
      change();
      tar = tarOf(parts); r = await go();
      assert.notEqual(r.status, 0);
      assert.match(r.stderr, said);
      assert.deepEqual(files(installed), accepted);
    }

    // A release from before the web root had its name: -l3-web.tar, its webroot.json as l3.json. Taken the same.
    const old = join(work, 'old-release');
    rmSync(old, {recursive: true, force: true});
    cpSync(out, old, {recursive: true});
    renameSync(join(old, 'webroot.json'), join(old, 'l3.json'));
    tar = tarOf(old);
    name = 'os-length3-linux-9.9.9-l3-web.tar';
    rmSync(join(tree, 'why/app/public/webroot'), {recursive: true, force: true});
    r = await go();
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual(files(join(tree, 'why/app/public/webroot')), files(out));
    name = 'os-length3-linux-9.9.9-webroot.tar';

    // A tar whose index is not the pinned one (a pack changed, its index renamed to match): refused, and why/app/public/webroot stays as it was.
    const bad = join(work, 'bad-release');
    rmSync(bad, {recursive: true, force: true});
    cpSync(out, bad, {recursive: true});
    const about = JSON.parse(readFileSync(join(bad, 'webroot.json'), 'utf8'));
    const index: Index = JSON.parse(readFileSync(join(bad, about.index.path), 'utf8'));
    const first = index.files[0];
    assert.ok(first);
    first.mode = 0o600;
    const json = Buffer.from(JSON.stringify(index));
    rmSync(join(bad, about.index.path));
    writeFileSync(join(bad, `index-${sha(json)}.json`), json);
    writeFileSync(join(bad, 'webroot.json'), JSON.stringify({...about, index: {path: `index-${sha(json)}.json`, sha256: sha(json), size: json.length}}));
    tar = tarOf(bad);
    r = await go();
    assert.notEqual(r.status, 0);
    assert.match(r.stderr, /this tree pins/);
    assert.deepEqual(files(join(tree, 'why/app/public/webroot')), files(out));
    // The pinned why, but not what the release's SHA256SUMS says of its file: refused too.
    tar = tarOf(out);
    sums = sha(Buffer.from('another'));
    r = await go();
    assert.notEqual(r.status, 0);
    assert.match(r.stderr, /SHA256SUMS of os-length3-linux-v9\.9\.9 says/);
  } finally { server.close(); }
});
