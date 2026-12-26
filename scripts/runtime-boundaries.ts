// Execution and distribution boundary imports, separate from why's own layer order.
// Host build/deployment entrances are checked too, with explicit facilities and no reverse runtime dependency.
import {readdirSync, readFileSync} from 'node:fs';
import {posix} from 'node:path';
import {references} from './imports.ts';
import {RICEBOX_PLATFORM_ENTRY, SODS_MACHINE_ENTRY, SODS_TREE_ENTRY, SODS_USERSPACE_ENTRY, SODS_USERSPACE_SOURCE,
  SODS_USERSPACE_TYPES, STAGED_WORKER_CLIENT, TSLINUX_FILES_ENTRY, TSLINUX_FILE_COMMANDS_ENTRY} from './units.ts';

export const ROOTS = ['ricebox/distribution/verification', 'ricebox/distribution/host/node', 'ricebox/distribution/build', 'ricebox/distribution/deployment', 'ricebox/distribution/integrations', 'ricebox/distribution/format', 'ricebox/distribution/runtime', 'ricebox/sods/src/sdk', 'ricebox/tslinux', 'ricebox/cowboy/host', 'ricebox/host'];
const indexedDb = 'why/api/indexeddb.ts';
const packedFile = 'ricebox/distribution/runtime/packed-file.ts';
// The public types that the host API implements and re-exports.
const sodsTypes = new Set([SODS_USERSPACE_TYPES, ...['acknowledged-output', 'mapped', 'write-ticket'].map(name => `ricebox/sods/src/${name}.d.mts`)]);
const fileProcess = 'ricebox/tslinux/file-process.ts';
const inside = (path: string, root: string) => path.startsWith(root + '/');
/** A root's programs run from Node: what the page's Worker is made of, in this process. */
const nodeGuest = 'ricebox/distribution/deployment/guest.ts', nodeRun = 'ricebox/distribution/deployment/run.ts';
const usesPlatform = new Set(['ricebox/tslinux', 'ricebox/distribution/runtime']);
/** Who starts a machine, or gives one its files or its devices. */
const machine = new Set([SODS_MACHINE_ENTRY, SODS_TREE_ENTRY]);
const usesMachine = new Set(['ricebox/distribution/runtime', 'ricebox/distribution/verification', 'ricebox/cowboy/host']);
// Adapters are allowed host facilities explicitly, not forbidden. Add a new adapter and its facilities here
// when its contract lands; do not allow node:* throughout the core to accommodate one adapter.
const hostImports: Record<string, readonly string[]> = {
  'ricebox/distribution/verification/language-cases.ts': ['node:fs'],
  'ricebox/distribution/verification/distribution.ts': ['node:fs','node:path'],
  'ricebox/distribution/verification/programs.ts': ['node:child_process','node:crypto','node:fs','node:os','node:path','node:url'],
  'ricebox/distribution/verification/commands.ts': ['node:child_process','node:fs','node:os','node:url','node:util'],
  'ricebox/distribution/host/node/hash.ts': ['node:crypto'],
  'ricebox/distribution/host/node/tar.ts': ['node:fs','node:zlib','node:stream'],
  'ricebox/distribution/verification/inventory.ts': ['node:fs','node:path'],
  'ricebox/distribution/deployment/local.ts': ['node:crypto','node:fs','node:path','node:zlib'],
  'ricebox/distribution/verification/guest/programs.ts': ['node:child_process','node:fs','node:os','node:path','node:url'],
  'ricebox/distribution/verification/stage-system-prompt.ts': ['node:child_process','node:crypto','node:fs','node:os','node:path','node:url','node:util'],
  'ricebox/distribution/deployment/guest.ts': ['node:fs','node:fs/promises','node:path'],
  'ricebox/distribution/deployment/run.ts': ['node:fs','node:path'],
  'ricebox/distribution/build/machine.ts': ['node:child_process','node:crypto','node:fs','node:path','node:url','node:zlib'],
  'ricebox/distribution/build/system-worker.ts': ['node:fs','node:path','esbuild'],
  'ricebox/distribution/build/npm.ts': ['node:fs','node:path','node:url','node:util'],
  'ricebox/distribution/build/publish-tree.ts': ['node:fs','node:path','node:url'],
  'ricebox/distribution/build/distribution.ts': ['node:child_process','node:crypto','node:fs','node:path','node:url','node:zlib'],
  'ricebox/distribution/build/compression-pool.ts': ['node:worker_threads'],
  'ricebox/distribution/build/compress.worker.ts': ['node:worker_threads','node:zlib'],
  'ricebox/distribution/build/package-database.ts': ['node:crypto','node:fs','node:path'],
  'ricebox/distribution/build/script-interpreters.ts': ['node:fs','node:path','node:url'],
  'ricebox/distribution/build/prepare.ts': ['node:fs','node:path','node:child_process','node:crypto','node:url'],
  'ricebox/distribution/build/version.ts': ['node:fs'],
  'ricebox/distribution/deployment/assets.ts': ['node:crypto','node:fs','node:path'],
  [RICEBOX_PLATFORM_ENTRY]: ['node:worker_threads', 'node:os', 'node:fs'],
};

export function allowed(from: string, specifier: string): boolean {
  // The storage adapter uses only the database supplied by its caller.
  if (from === indexedDb) return false;
  // Host facilities belong only to the concrete host entrances listed above, never the portable formats.
  if (hostImports[from]?.includes(specifier)) return true;
  if (specifier === '<computed worker source>') return from === STAGED_WORKER_CLIENT;
  if (!specifier.startsWith('./') && !specifier.startsWith('../')) return false;
  const target = posix.normalize(posix.join(posix.dirname(from), specifier.split(/[?#]/)[0]!));
  if (from === SODS_USERSPACE_SOURCE)
    return target === SODS_USERSPACE_TYPES ||
      ['contracts','image','index','mapped'].some(name => target === 'ricebox/sods/src/sdk/' + name + '.ts');
  if (target === SODS_USERSPACE_SOURCE) return from === TSLINUX_FILE_COMMANDS_ENTRY;
  if (sodsTypes.has(target)) return from === fileProcess && target === SODS_USERSPACE_TYPES || inside(from, 'ricebox/sods/src/sdk');
  if (target === SODS_USERSPACE_ENTRY && (from === TSLINUX_FILE_COMMANDS_ENTRY || from === fileProcess)) return false;
  const owner = ROOTS.find(root => inside(from, root));
  if (!owner || target.includes('/test/') || /\.(test|spec)\./.test(target)) return false;
  if (target === packedFile && owner === 'ricebox/distribution/runtime') return false;
  if (target === TSLINUX_FILES_ENTRY) return from === packedFile;
  if (target === TSLINUX_FILE_COMMANDS_ENTRY) return from === packedFile;
  if (target === RICEBOX_PLATFORM_ENTRY) return usesPlatform.has(owner) || owner === 'ricebox/host';
  if (inside(target, owner)) return true;
  if (from === nodeGuest && inside(target, 'ricebox/distribution/runtime')) return true;
  if (from === nodeRun && target === 'ricebox/distribution/build/machine.ts') return true;
  if (machine.has(target)) return usesMachine.has(owner) || from === nodeGuest || from === nodeRun;
  if (owner === 'ricebox/tslinux') return target === SODS_USERSPACE_ENTRY;
  if (owner === 'ricebox/distribution/verification') return ['ricebox/distribution/format','ricebox/distribution/deployment','ricebox/distribution/host/node','ricebox/distribution/runtime'].some(root => inside(target,root)) || target === 'ricebox/distribution/build/machine.ts';
  if (owner === 'ricebox/distribution/integrations') return inside(target, 'ricebox/distribution/build') || inside(target, 'ricebox/distribution/deployment');
  if (owner === 'ricebox/distribution/host/node') return inside(target, 'ricebox/distribution/format');
  if (from === 'ricebox/distribution/build/npm.ts' &&
      target === 'ricebox/toolchain/package-typescript.ts') return true;
  if (owner === 'ricebox/distribution/build' || owner === 'ricebox/distribution/deployment') return inside(target, 'ricebox/distribution/format') || inside(target, 'ricebox/distribution/host/node');
  return owner === 'ricebox/distribution/runtime' && inside(target, 'ricebox/distribution/format');
}

export function violations(sources: Record<string, string>): string[] {
  return Object.entries(sources).flatMap(([file, source]) => references(source)
    .filter(specifier => !allowed(file, specifier)).map(specifier => `${file} -> ${specifier}`)).sort();
}

/** Missing roots fail, rather than silently passing a partial checkout. */
export function runtimeSources(repository: string): Record<string, string> {
  const sources: Record<string, string> = {};
  const walk = (path: string) => {
    for (const e of readdirSync(posix.join(repository, path), {withFileTypes: true})) {
      const file = posix.join(path, e.name);
      if (e.isDirectory()) { if (e.name !== 'test') walk(file); }
      else if (/\.(ts|mjs)$/.test(e.name) && !/\.(test|spec|d)\.(ts|mjs)$/.test(e.name)) sources[file] = readFileSync(posix.join(repository, file), 'utf8');
    }
  };
  for (const root of ROOTS) walk(root);
  sources[SODS_USERSPACE_SOURCE] = readFileSync(posix.join(repository, SODS_USERSPACE_SOURCE), 'utf8');
  sources[indexedDb] = readFileSync(posix.join(repository, indexedDb), 'utf8');
  return sources;
}
