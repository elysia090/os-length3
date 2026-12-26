// Execution and distribution boundary imports, separate from why's own layer order.
// Host build/deployment entrances are checked too, with explicit facilities and no reverse runtime dependency.
import {readdirSync, readFileSync} from 'node:fs';
import {posix} from 'node:path';
import {references} from './imports.ts';
import {HOST_IMAGE_READER, HOST_WASM_IMAGE, RICEBOX_PLATFORM_ENTRY, SODS_SYSTEM_ENTRY, SODS_USER_ABI, SODS_USERSPACE_ENTRY,
  SODS_USERSPACE_SOURCE, SODS_USERSPACE_TYPES, TSLINUX_FILES_ENTRY, TSLINUX_FILE_COMMANDS_ENTRY, TSLINUX_ENTRY} from './units.ts';

export const ROOTS = ['ricebox/distribution/verification', 'ricebox/distribution/host/node', 'ricebox/distribution/build', 'ricebox/distribution/deployment', 'ricebox/distribution/integrations', 'ricebox/distribution/format', 'ricebox/distribution/runtime', 'ricebox/sods/src/sdk', 'ricebox/tslinux', 'ricebox/cowboy/host', 'ricebox/host'];
const indexedDb = 'why/api/indexeddb.ts';
const packedFile = 'ricebox/distribution/runtime/packed-file.ts';
// The trees that hand TSLinux its files, without its kernel.
const usesFiles = new Set([packedFile, 'ricebox/distribution/runtime/indexed-tree.ts', 'ricebox/distribution/runtime/prepared-tree.ts']);
// The public types that the host API implements and re-exports.
const sodsTypes = new Set([SODS_USERSPACE_TYPES, ...['acknowledged-output', 'mapped', 'write-ticket'].map(name => `ricebox/sods/src/${name}.d.mts`)]);
const fileProcess = 'ricebox/tslinux/file-process.ts';
const wasmImageConsumers = new Set(['ricebox/tslinux/kernel/process.ts',
  'ricebox/distribution/format/wasm-image.ts', 'ricebox/distribution/runtime/prepare-image.ts']);
const inside = (path: string, root: string) => path.startsWith(root + '/');
const usesPlatform = new Set(['ricebox/tslinux', 'ricebox/distribution/runtime', 'ricebox/distribution/verification']);
const publicSods = new Set(['ricebox/sods/runtime/translate.ts']);
// Adapters are allowed host facilities explicitly, not forbidden. Add a new adapter and its facilities here
// when its contract lands; do not allow node:* throughout the core to accommodate one adapter.
const hostImports: Record<string, readonly string[]> = {
  'ricebox/distribution/verification/language-cases.ts': ['node:fs'],
  'ricebox/distribution/verification/distribution.ts': ['node:fs','node:path'],
  'ricebox/distribution/verification/programs.ts': ['node:child_process','node:crypto','node:fs','node:os','node:path','node:url'],
  'ricebox/distribution/verification/published-local.ts': ['node:fs','node:fs/promises','node:path','node:stream','node:url'],
  'ricebox/distribution/verification/commands.ts': ['node:child_process','node:fs','node:os','node:url','node:util'],
  'ricebox/distribution/host/node/hash.ts': ['node:crypto'],
  'ricebox/distribution/host/node/tar.ts': ['node:fs','node:zlib','node:stream'],
  'ricebox/distribution/verification/inventory.ts': ['node:fs','node:path'],
  'ricebox/distribution/deployment/local.ts': ['node:crypto','node:fs','node:path','node:zlib'],
  'ricebox/distribution/build/npm.ts': ['node:fs','node:path','node:url','node:util'],
  'ricebox/distribution/build/published-worker.ts': ['node:fs','node:os','node:path','esbuild'],
  'ricebox/distribution/build/publish-tree.ts': ['node:fs','node:path','node:url'],
  'ricebox/distribution/build/distribution.ts': ['node:child_process','node:crypto','node:fs','node:path','node:url','node:zlib'],
  'ricebox/distribution/build/compression-pool.ts': ['node:worker_threads'],
  'ricebox/distribution/build/compress.worker.ts': ['node:worker_threads','node:zlib'],
  'ricebox/distribution/build/framed-aot.ts': ['node:crypto','node:fs','node:path','node:zlib'],
  'ricebox/distribution/build/aot-cache.ts': ['node:child_process','node:crypto','node:fs','node:os','node:path'],
  'ricebox/distribution/build/muk-artifact.ts': ['node:child_process','node:crypto','node:fs','node:path','node:url'],
  'ricebox/distribution/build/package-database.ts': ['node:crypto','node:fs','node:path'],
  'ricebox/distribution/build/script-interpreters.ts': ['node:fs','node:path','node:url'],
  'ricebox/distribution/build/prepare.ts': ['node:fs','node:path','node:child_process','node:crypto','node:url'],
  'ricebox/distribution/build/version.ts': ['node:fs'],
  'ricebox/distribution/deployment/assets.ts': ['node:crypto','node:fs','node:path'],
  [RICEBOX_PLATFORM_ENTRY]: ['node:worker_threads', 'node:os', 'node:fs'],
  // The existing CLI is executable but must not become an importable runtime dependency.
  'ricebox/tslinux/run.ts': ['node:child_process', 'node:crypto', 'node:fs', 'node:path', 'node:url'],
};

export function allowed(from: string, specifier: string): boolean {
  // The storage adapter uses only the database supplied by its caller.
  if (from === indexedDb) return false;
  // Host facilities belong only to the concrete host entrances listed above, never the portable formats.
  if (hostImports[from]?.includes(specifier)) return true;
  if (!specifier.startsWith('./') && !specifier.startsWith('../')) return false;
  const target = posix.normalize(posix.join(posix.dirname(from), specifier.split(/[?#]/)[0]!));
  if (from === SODS_USERSPACE_SOURCE)
    return target === SODS_USERSPACE_TYPES ||
      ['contracts','image','index','mapped'].some(name => target === 'ricebox/sods/src/sdk/' + name + '.ts');
  if (target === SODS_USERSPACE_SOURCE) return from === TSLINUX_FILE_COMMANDS_ENTRY;
  if (sodsTypes.has(target)) return from === fileProcess && target === SODS_USERSPACE_TYPES || inside(from, 'ricebox/sods/src/sdk');
  if (target === SODS_USERSPACE_ENTRY && (from === TSLINUX_FILE_COMMANDS_ENTRY || from === fileProcess)) return false;
  const owner = ROOTS.find(root => inside(from, root));
  if (!owner || target === 'ricebox/tslinux/run.ts' || target.includes('/test/') || /\.(test|spec)\./.test(target)) return false;
  if (target === packedFile && owner === 'ricebox/distribution/runtime') return false;
  if (target === TSLINUX_FILES_ENTRY) return usesFiles.has(from);
  if (target === TSLINUX_FILE_COMMANDS_ENTRY) return from === packedFile;
  if (target === HOST_WASM_IMAGE) return wasmImageConsumers.has(from);
  if (target === HOST_IMAGE_READER) return owner === 'ricebox/tslinux' || from === 'ricebox/distribution/runtime/deployed-code.ts';
  if (target === RICEBOX_PLATFORM_ENTRY) return usesPlatform.has(owner) || owner === 'ricebox/host';
  if (inside(target, owner)) return true;
  if (owner === 'ricebox/tslinux') return publicSods.has(target) || SODS_USER_ABI.includes(target) || target === SODS_USERSPACE_ENTRY;
  if (owner === 'ricebox/distribution/verification') return ['ricebox/distribution/format','ricebox/distribution/deployment','ricebox/distribution/host/node','ricebox/distribution/runtime'].some(root => inside(target,root)) || publicSods.has(target) || target === TSLINUX_ENTRY || target === 'ricebox/distribution/build/muk-artifact.ts';
  if (owner === 'ricebox/distribution/integrations') return inside(target, 'ricebox/distribution/build') || inside(target, 'ricebox/distribution/deployment');
  if (owner === 'ricebox/distribution/host/node') return inside(target, 'ricebox/distribution/format');
  if ((from === 'ricebox/distribution/build/npm.ts' || from === 'ricebox/distribution/build/published-worker.ts') &&
      target === 'ricebox/toolchain/package-typescript.ts') return true;
  if (owner === 'ricebox/distribution/build' || owner === 'ricebox/distribution/deployment') return inside(target, 'ricebox/distribution/format') || inside(target, 'ricebox/distribution/host/node');
  if (owner === 'ricebox/distribution/runtime') return inside(target, 'ricebox/distribution/format') || publicSods.has(target) || target === TSLINUX_ENTRY || target === SODS_SYSTEM_ENTRY;
  return owner === 'ricebox/cowboy/host' && target === TSLINUX_ENTRY;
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
