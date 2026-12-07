// Opt-in production WHY browser artifact. The old archive is an offline
// input, not an alternate authority in this build's public files.
import {cpSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, renameSync, rmSync, writeFileSync} from 'node:fs';
import {dirname, isAbsolute, join, relative, resolve, sep} from 'node:path';
import {fileURLToPath} from 'node:url';
import {normalizePath, type Plugin} from 'vite';
import {buildPublishedWorker} from '../../ricebox/distribution/build/published-worker.ts';
import {buildPublishedNamespace, launchPublished} from '../../ricebox/distribution/deployment/indexed.ts';
import {guestLinkPath, openDistribution, visitDistributionAssets} from '../../ricebox/distribution/deployment/local.ts';
import {releaseIndexAsset, type Index} from '../../ricebox/distribution/format/manifest.ts';

import type {RiceboxArtifact} from './ricebox-artifact.ts';

const program = '/usr/bin/bash', shell = '/bin/bash';
const onlyDigest = /^[a-f0-9]{64}$/;

function resolveShell(index: Index, spelling: string) {
  const links = new Map(index.links.map(({path, target}) => [path, target]));
  for (let n = 0; n <= 40; n++) {
    const parts = spelling.slice(1).split('/');
    let i = 1, target: string | undefined;
    for (; i <= parts.length; i++) if ((target = links.get('/' + parts.slice(0, i).join('/'))) !== undefined) break;
    if (target === undefined) return index.files.find(f => f.path === spelling);
    spelling = guestLinkPath('/' + parts.slice(0, i).join('/'), target, parts.slice(i));
  }
  throw new Error('WHY published shell symlink depth exceeded');
}

/** Prepare only authenticated namespace metadata before linking the app.
 * Publication separately verifies each physical body as it passes its bytes
 * to the writer; no inspection/copy of pack bodies at browser startup. */
export async function pinnedBrowserRoot(directory: string, expected: string, artifact?: RiceboxArtifact) {
  if (!onlyDigest.test(expected)) throw new Error('WHY indexed browser requires a trusted index SHA-256');
  const input = openDistribution(directory);
  const pages = new Map<string, Buffer>();
  try {
    const {about, index} = input;
    if (releaseIndexAsset(about).sha256 !== expected) throw new Error('WHY staged index does not match the trusted SHA-256');
    if (!index.execution || index.translations.length) throw new Error('WHY indexed browser requires a published execution root, not an archive profile');
    const selected = index.files.find(f => f.path === program), asked = resolveShell(index, shell);
    const first = index.execution.programs.find(p => p.path === program);
    if (!first || !selected?.len || !asked || !(asked.mode & 0o111) ||
        selected.pack !== asked.pack || selected.at !== asked.at || selected.len !== asked.len) {
      throw new Error('WHY indexed browser requires the canonical Bash startup inode');
    }
    const {namespace} = buildPublishedNamespace(about, index, (name, at, len) =>
      input.readRange(name, at, len, Buffer.alloc(len)), (name, bytes) => pages.set(name, bytes));
    // The pinned local package runs authenticated bundle ELF through its
    // translator from the outset; it cannot switch into or out of sealed AOT.
    const activation = await launchPublished(namespace, program, shell, artifact ? null : first, name => {
      const bytes = pages.get(name);
      if (!bytes) throw new Error('WHY launch names an unpublished namespace page');
      return bytes;
    }, artifact?.execProfile);
    const metadata = JSON.stringify(about);
    return {activation, pages, visit(take: (name: string, bytes: Buffer) => void) {
      for (const [name, bytes] of pages) take(name, bytes);
      const seen = new Set<string>();
      visitDistributionAssets(directory, {base: 'webroot'}, (path, bytes) => {
        if (path === 'webroot/webroot.json' && JSON.stringify(JSON.parse(bytes.toString('utf8'))) !== metadata) {
          throw new Error('WHY staged release changed during the build');
        }
        const name = path.slice('webroot/'.length);
        artifact?.verifyGuestAsset(name, bytes);
        if ((name.startsWith('packs/') || name.startsWith('blobs/')) && !seen.has(name)) {
          seen.add(name);
          take(name, bytes);
        }
      });
    }};
  } finally { input.close(); }
}

// Resolve through any existing ancestor before Vite clears its output;
// an explicit source must never be that output or be located inside it.
const physical = (path: string): string => lstatSync(path, {throwIfNoEntry: false})
  ? realpathSync(path) : join(physical(dirname(path)), relative(dirname(path), path));
const contains = (parent: string, path: string): boolean => {
  const rel = relative(parent, path);
  return !isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + sep);
};

export function publishedWebroot(host: 'web' | 'native', directory: string | undefined, expected: string | undefined, artifact?: RiceboxArtifact): Plugin {
  if (host !== 'web' || !directory || !expected || !onlyDigest.test(expected)) {
    throw new Error('WHY indexed browser requires both WHY_INDEXED_WEBROOT and WHY_INDEXED_WEBROOT_SHA256 in a web build');
  }
  const source = realpathSync(directory);
  const entry = normalizePath(fileURLToPath(new URL('../prompt/userland.ts', import.meta.url)));
  const replacement = fileURLToPath(new URL('../prompt/userland.indexed.ts', import.meta.url));
  const repository = fileURLToPath(new URL('../..', import.meta.url));
  let release: Awaited<ReturnType<typeof pinnedBrowserRoot>>, worker: Awaited<ReturnType<typeof buildPublishedWorker>>, publicDir: string;
  return {
    name: 'why-indexed-browser',
    enforce: 'pre',
    async config(_config, env) {
      if (env.command !== 'build') throw new Error('WHY indexed browser is a production build profile; serve the built artifact');
      release = await pinnedBrowserRoot(source, expected, artifact);
      worker = artifact?.workers ?? await buildPublishedWorker(repository);
      return {define: {__WHY_WEBROOT_LAUNCH__: JSON.stringify(release.activation)}, build: {copyPublicDir: false}};
    },
    configResolved(config) {
      const out = physical(resolve(config.root, config.build.outDir));
      publicDir = config.publicDir;
      if (contains(out, source) || (publicDir && contains(out, physical(publicDir)))) {
        throw new Error('WHY build output would overwrite its indexed or public source');
      }
    },
    async resolveId(specifier, importer, options) {
      if (!importer || !specifier.endsWith('/userland.ts')) return;
      const selected = await this.resolve(specifier, importer, {...options, skipSelf: true});
      if (selected && normalizePath(selected.id) === entry) return replacement;
    },
    generateBundle(_options, bundle) {
      for (const [fileName, source] of worker) {
        if (Object.hasOwn(bundle, fileName)) throw new Error('WHY staged Worker asset collides with ' + fileName);
        this.emitFile({type: 'asset', fileName, source});
      }
    },
    writeBundle({dir}) {
      if (!dir) throw new Error('WHY indexed browser needs a directory output');
      const out = join(dir, 'webroot'), stage = mkdtempSync(join(dir, '.why-indexed-'));
      try {
        release.visit((name, bytes) => {
          const file = join(stage, name);
          mkdirSync(dirname(file), {recursive: true});
          writeFileSync(file, bytes, {flag: 'wx'});
        });
        // Keep the app's ordinary static files, never its old webroot.
        if (publicDir) for (const name of readdirSync(publicDir)) if (name !== 'webroot') {
          cpSync(join(publicDir, name), join(dir, name), {recursive: true, force: false, errorOnExist: true});
        }
        renameSync(stage, out);
        if (artifact) writeFileSync(join(dir, 'ricebox-dependency.json'), artifact.receipt, {flag: 'wx'});
      } finally { rmSync(stage, {recursive: true, force: true}); }
    },
  };
}
