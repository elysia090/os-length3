// Verify and collect only the assets named by a prepared distribution.
// No bundler, composition or execution dependency; the caller owns the returned bytes.
import {closeSync, constants, fstatSync, lstatSync, openSync, readFileSync, readSync} from 'node:fs';
import {join} from 'node:path';
import {maxSystemObjectBytes, parseSystemRelease, systemObjects} from '../format/system-release.ts';
import {packedSystemWorker, packedSystemWorkerPin, systemManifestPath} from '../format/system-prompt-route.ts';
import {visitDistributionAssets} from './local.ts';
import {sha256} from '../host/node/hash.ts';
import {cpuModulePath, packedWorker, packedWorkerManifest, publishedCpuPath, publishedWorkerPath, workerAssets} from '../format/worker-route.ts';

// BrowserModules is also a documented generic/dev packaging API, which
// still owns the explicit older loader. A stage with a published pin cannot
// select it, and does not expose these standalone entries to the browser.
export const legacyBrowserEntries = Object.freeze([
  'distribution/runtime/root.js', 'distribution/runtime/worker.js', 'distribution/runtime/published-client.js',
  'distribution/runtime/execution-profile.js', 'distribution/runtime/check.worker.js',
  'distribution/runtime/pretranslate.js', 'distribution/runtime/translate.worker.js',
]);

/** Copy native ES modules from the built npm package, preserving relative Worker URLs. */
export function browserModules({display = false, published = false}: {display?: boolean; published?: boolean} = {}): Map<string, Buffer> {
  const packageFiles = new URL('../../', import.meta.url);
  const read = (path: string) => {
    const parts = path.split('/');
    for (let i = 1; i <= parts.length; i++) {
      const stat = lstatSync(new URL(parts.slice(0, i).join('/'), packageFiles));
      if (i === parts.length ? !stat.isFile() : !stat.isDirectory()) {
        throw new Error(`ricebox: browser module path is not a regular file: ${path}`);
      }
    }
    return readFileSync(new URL(path, packageFiles));
  };
  const {v, core, display: optional} = JSON.parse(read('distribution/deployment/browser-modules.json').toString('utf8'));
  if (v !== 1 || !Array.isArray(core) || !Array.isArray(optional)) throw new Error('ricebox: invalid browser module manifest');
  const paths = [...core, ...optional];
  const browser = /^(?:host\/platform\.js|(?:distribution\/(?:format|runtime)|sods\/runtime|tslinux|everyday\/src)(?:\/[a-z0-9-]+)*\/[a-z0-9.-]+\.js)$/;
  if (paths.some(path => typeof path !== 'string' || !browser.test(path)) || new Set(paths).size !== paths.length ||
      !core.includes('distribution/runtime/root.js') || core.some(path => path.startsWith('everyday/')) ||
      !optional.includes('everyday/src/surface.js')) throw new Error('ricebox: invalid browser module manifest paths');
  if (!published) return new Map((display ? paths : core).map((path: string) => [workerAssets + path, read(path)]));
  const {v: version, files} = JSON.parse(read(packedWorkerManifest).toString('utf8'));
  if (version !== 1 || !Array.isArray(files)) throw new Error('ricebox: invalid published Worker manifest');
  const assets = new Map<string, Buffer>();
  for (const row of files) {
    if (!row || typeof row.path !== 'string' || assets.has(row.path) ||
        (row.path !== publishedWorkerPath && !cpuModulePath.test(row.path)) ||
        !Number.isSafeInteger(row.size) || row.size <= 0 ||
        typeof row.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(row.sha256)) {
      throw new Error('ricebox: invalid published Worker asset');
    }
    const bytes = read(row.path === publishedWorkerPath ? packedWorker : row.path.slice(workerAssets.length));
    if (bytes.length !== row.size || sha256(bytes) !== row.sha256) throw new Error('ricebox: wrong published Worker asset: ' + row.path);
    assets.set(row.path, bytes);
  }
  if (!assets.has(publishedWorkerPath) || !assets.has(publishedCpuPath)) throw new Error('ricebox: missing published Worker entry');
  for (const path of ['distribution/runtime/retire-worker.js', ...(display ? optional : [])]) {
    assets.set(workerAssets + path, read(path));
  }
  return assets;
}

export function distributionAssets(directory: string, options: {base?: string; maxAssetBytes?: number} = {}) {
  const result = new Map<string, Buffer>();
  visitDistributionAssets(directory, options, (name, bytes) => result.set(name, bytes));
  return result;
}

type Store = (name: string, bytes: Buffer) => void;
function sized(path: string | URL, upper: number, exact?: number) {
  if (!lstatSync(path).isFile()) throw new Error('Not a regular system asset: ' + path);
  const fd = openSync(path, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0));
  try {
    const initial = fstatSync(fd);
    if (!initial.isFile() || initial.size < 1 || initial.size > upper ||
        (exact !== undefined && exact !== initial.size))
      throw new Error('Invalid system asset size: ' + path);
    const bytes = Buffer.alloc(initial.size);
    for (let at = 0; at < bytes.length;) {
      const count = readSync(fd, bytes, at, bytes.length - at, at);
      if (!count) throw new Error('Truncated system asset: ' + path);
      at += count;
    }
    if (fstatSync(fd).size !== bytes.length) throw new Error('Changing system asset: ' + path);
    return bytes;
  } finally { closeSync(fd); }
}
const packaged = (name: string, upper: number) => sized(new URL('../../' + name, import.meta.url), upper);

export function visitSystemRelease(root: string, releaseSha256: string, store: Store) {
  const manifest = sized(join(root, 'release.json'), 1 << 20);
  if (sha256(manifest) !== releaseSha256) throw new Error('System release does not match its trusted pin');
  const m = parseSystemRelease(manifest);
  store(systemManifestPath, manifest);
  for (const name of systemObjects) {
    const descriptor = m.objects[name];
    if (!descriptor) continue;
    const bytes = sized(join(root, descriptor.file), maxSystemObjectBytes, descriptor.bytes);
    if (sha256(bytes) !== descriptor.sha256) throw new Error('System asset identity mismatch: ' + descriptor.file);
    for (let i = 0; i < descriptor.chunks.length; ++i) {
      const at = i * descriptor.chunkBytes;
      if (sha256(bytes.subarray(at, at + descriptor.chunkBytes)) !== descriptor.chunks[i])
        throw new Error('System asset extent identity mismatch: ' + descriptor.file);
    }
    store(systemManifestPath.slice(0, -'release.json'.length) + descriptor.file, bytes);
  }
}

export function stageSystemRelease(root: string, releaseSha256: string, store: Store) {
  visitSystemRelease(root, releaseSha256, store);
  const worker = packaged(packedSystemWorker, 2 << 20);
  const workerPin = packaged(packedSystemWorkerPin, 128).toString('ascii').trim();
  if (sha256(worker) !== workerPin) throw new Error('System Prompt Worker does not match its package identity');
  store(publishedWorkerPath, worker);
  store(workerAssets + 'distribution/runtime/retire-worker.js', packaged('distribution/runtime/retire-worker.js', 1 << 20));
}
