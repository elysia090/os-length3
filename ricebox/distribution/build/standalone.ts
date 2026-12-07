#!/usr/bin/env node
// Compose an owned Linux x86-64 artifact from explicit verified local inputs.
import {execFileSync} from 'node:child_process';
import {chmodSync, copyFileSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync} from 'node:fs';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {transform} from 'esbuild';
import {packageBrowserManifest, packageTypeScript} from '../../toolchain/package-typescript.ts';
import {legacyBrowserEntries} from '../deployment/assets.ts';
import {visitDistributionAssets} from '../deployment/local.ts';
import {packedWorker, publishedWorkerPath, workerAssets} from '../format/worker-route.ts';
import {sha256} from '../host/node/hash.ts';
import {bundledWorkerProfiles, digest, readPayload, type OwnedFile} from '../format/standalone-manifest.ts';
import {buildPublishedWorker, packagePublishedWorker} from './published-worker.ts';
import {releaseVersion} from './version.ts';

const repository = fileURLToPath(new URL('../../../', import.meta.url));
const version = releaseVersion();
const core = 'ricebox/distribution/runtime/root.ts';
const display = 'ricebox/everyday/src/surface.ts';
const starter = 'ricebox/distribution/starter/';

function newDirectory(path: string) {
  if (lstatSync(path, {throwIfNoEntry: false})) throw new Error('Refusing to replace an existing path: ' + path);
}

function regularFiles(root: string, prefix = ''): string[] {
  return readdirSync(join(root, prefix), {withFileTypes: true}).flatMap(e => {
    const name = prefix + e.name;
    if (e.isDirectory()) return regularFiles(root, name + '/');
    if (!e.isFile()) throw new Error('Unexpected payload file type: ' + name);
    return [name];
  }).sort();
}

async function build(input: string, pinFile: string, node: string, nodePin: string, license: string, output: string) {
  if (process.platform !== 'linux' || process.arch !== 'x64') throw new Error('This artifact is built and qualified for Linux x86-64.');
  const pins = JSON.parse(readFileSync(pinFile, 'utf8')) as {webrootSha256: string; mukSha256: string};
  if (!digest(pins.webrootSha256) || !digest(pins.mukSha256) || !digest(nodePin)) throw new Error('Expected exact SHA-256 input pins.');
  if (sha256(readFileSync(node)) !== nodePin) throw new Error('Host Node executable fails its pin.');
  newDirectory(output);
  const nodeVersion = execFileSync(node, ['-p', 'JSON.stringify([process.platform,process.arch,process.versions.node])'],
    {env: {...process.env, NODE_OPTIONS: '', NODE_PATH: ''}, encoding: 'utf8'}).trim();
  const [platform, arch, nodeRelease] = JSON.parse(nodeVersion) as [string, string, string];
  const [major, minor] = nodeRelease.split('.').map(Number);
  if (platform !== 'linux' || arch !== 'x64' || major === undefined || minor === undefined ||
      major < 22 || (major === 22 && minor < 18)) throw new Error('Expected a pinned Node 22.18+ Linux x86-64 executable.');

  mkdirSync(dirname(output), {recursive: true});
  const scratch = mkdtempSync(join(dirname(output), '.ricebox-bundle-'));
  const out = join(scratch, 'Ricebox');
  const payload = join(out, 'payload');
  const modules = join(payload, 'modules');
  try {
    const {about, index} = visitDistributionAssets(input, {}, (name, bytes) => {
      if (!name.startsWith('ricebox/')) throw new Error('Unexpected prepared asset: ' + name);
      const relative = name.slice('ricebox/'.length);
      const pin = relative === 'webroot.json' ? pins.webrootSha256 : relative === 'muk.json' ? pins.mukSha256 : undefined;
      if (pin && sha256(bytes) !== pin) throw new Error('Prepared guest fails its pin: ' + relative);
      const dest = join(payload, 'guest', relative);
      mkdirSync(dirname(dest), {recursive: true});
      writeFileSync(dest, bytes, {flag: 'wx'});
    });
    if (about.name !== 'ricebox' || about.version !== version || !index.execution || index.translations.length ||
        !lstatSync(join(payload, 'guest', 'muk.json'), {throwIfNoEntry: false})?.isFile()) {
      throw new Error('Expected the matching indexed standalone Ricebox guest, not a historical product root.');
    }
    packageTypeScript(repository, modules, [core, display, starter + 'local.ts', starter + 'shell.ts'], path => {
      if (!/^ricebox\/(distribution\/(?:runtime|format|deployment|starter|host\/node)|sods\/runtime|everyday\/(?:src|terminal))\//.test(path) ||
          !path.endsWith('.ts') || /\/test\/|\.(?:test|spec)\.ts$/.test(path)) throw new Error('Unexpected standalone module: ' + path);
    });
    packageBrowserManifest(modules, core, display);
    const workerAssetsByPath = await buildPublishedWorker(repository, modules);
    packagePublishedWorker(modules, workerAssetsByPath);
    for (const name of ['index.html', 'shell.css']) copyFileSync(join(repository, starter, name), join(modules, starter, name));
    const shell = join(modules, starter, 'shell.js');
    const {code} = await transform(readFileSync(shell, 'utf8'), {
      loader: 'js', format: 'esm', minifySyntax: true, define: {RICEBOX_STANDALONE_SHELL: 'true'},
    });
    if (/import\s*\(\s*['"]\.\.\/runtime\/root\.js/.test(code)) throw new Error('Standalone UI contains the archive loader.');
    writeFileSync(shell, code);
    for (const name of regularFiles(modules)) {
      if (name.endsWith('.ts') || legacyBrowserEntries.some(entry => name === 'ricebox/' + entry)) rmSync(join(modules, name));
    }
    writeFileSync(join(modules, 'package.json'), '{"type":"module"}\n', {flag: 'wx'});
    const files = regularFiles(payload).map((file): OwnedFile => {
      const bytes = readFileSync(join(payload, file));
      return {file, size: bytes.length, sha256: sha256(bytes)};
    });
    const manifest = readPayload({schema: 1, version, guest: {directory: 'guest', ...pins,
      indexSha256: about.index.sha256, rootSha256: about.sha256},
      worker: {v: 1, profiles: bundledWorkerProfiles, files: [...workerAssetsByPath].map(([path, bytes]) => ({path,
        file: 'modules/ricebox/' + (path === publishedWorkerPath ? packedWorker : path.slice(workerAssets.length)),
        size: bytes.length, sha256: sha256(bytes)}))}, files});
    writeFileSync(join(payload, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n', {flag: 'wx'});

    const host = join(out, 'host');
    mkdirSync(host);
    copyFileSync(node, join(host, 'node'));
    if (sha256(readFileSync(join(host, 'node'))) !== nodePin) throw new Error('Host runtime changed during packaging.');
    chmodSync(join(host, 'node'), 0o755);
    copyFileSync(license, join(host, 'NODE-LICENSE'));
    writeFileSync(join(host, 'node.json'), JSON.stringify({version: nodeRelease, sha256: nodePin}) + '\n', {flag: 'wx'});
    writeFileSync(join(out, 'ricebox'), [
      '#!/bin/sh', 'set -eu',
      'case "$0" in /*) launch=$0 ;; *) launch=$PWD/$0 ;; esac',
      'bundle=${launch%/*}', 'unset NODE_OPTIONS NODE_PATH',
      'exec "$bundle/host/node" "$bundle/payload/modules/ricebox/distribution/starter/local.js" "$@"', '',
    ].join('\n'), {flag: 'wx', mode: 0o755});
    newDirectory(output);
    renameSync(out, output);
  } finally {
    rmSync(scratch, {recursive: true, force: true});
  }
}

const args = process.argv.slice(2);
if (args.length !== 6) throw new Error('usage: node ricebox/distribution/build/standalone.ts PREPARED PINS_JSON NODE NODE_SHA256 NODE_LICENSE NEW_DIRECTORY');
await build(args[0]!, args[1]!, resolve(args[2]!), args[3]!, args[4]!, resolve(args[5]!));
