// Build-only reader of a separately issued Ricebox artifact. The caller's
// pin (not the artifact's own manifest) authorizes both the guest and Worker.
import {createHash} from 'node:crypto';
import {closeSync, constants, fstatSync, lstatSync, openSync, readFileSync, realpathSync} from 'node:fs';
import {join} from 'node:path';
import type {IndexedExecutionProfile} from '../../ricebox/distribution/format/activation.ts';
import {releaseIndexAsset, type About} from '../../ricebox/distribution/format/manifest.ts';
import {cpuModulePath, publishedCpuPath, publishedWorkerPath} from '../../ricebox/distribution/format/worker-route.ts';

const riceboxVersion = '0.0.1';
const execProfile: IndexedExecutionProfile = 'indexed-sods-v1';
const digest = /^[0-9a-f]{64}$/;
const component = /^(?!\.{1,2}$)[a-zA-Z0-9_.-]+$/;
const maxMetadata = 8 * 2 ** 20;
const maxWorkers = 64 * 2 ** 20;
const sha = (bytes: Buffer) => createHash('sha256').update(bytes).digest('hex');

function asObject(value: unknown, where: string): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new Error('WHY Ricebox artifact: expected object at ' + where);
  }
  return value as Record<string, unknown>;
}

function needSha(value: unknown, where: string): string {
  if (typeof value !== 'string' || !digest.test(value)) {
    throw new Error('WHY Ricebox artifact: invalid SHA-256 for ' + where);
  }
  return value;
}

function at(root: string, name: string, directory: boolean): string {
  const parts = name.split('/');
  if (!parts.every(part => component.test(part))) throw new Error('WHY Ricebox artifact: invalid asset path ' + name);
  let path = root;
  for (const [index, part] of parts.entries()) {
    path = join(path, part);
    const st = lstatSync(path);
    const expectDirectory = directory || index < parts.length - 1;
    if (expectDirectory ? !st.isDirectory() : !st.isFile()) {
      throw new Error('WHY Ricebox artifact: not a plain ' + (expectDirectory ? 'directory: ' : 'file: ') + name);
    }
  }
  return path;
}

function file(root: string, name: string, wanted: string, cap: number, size?: number): Buffer {
  const fd = openSync(at(root, name, false), constants.O_RDONLY | constants.O_NOFOLLOW);
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile() || stat.size > cap || (size !== undefined && stat.size !== size)) {
      throw new Error('WHY Ricebox artifact: wrong size or kind for ' + name);
    }
    const bytes = readFileSync(fd);
    if (bytes.length !== stat.size || sha(bytes) !== wanted) {
      throw new Error('WHY Ricebox artifact: wrong SHA-256 for ' + name);
    }
    return bytes;
  } finally { closeSync(fd); }
}

export interface RiceboxArtifact {
  readonly guest: string;
  readonly indexSha256: string;
  readonly execProfile: IndexedExecutionProfile;
  readonly workers: ReadonlyMap<string, Buffer>;
  readonly receipt: string;
  /** Rebind trusted metadata to the exact snapshots the publisher visits. */
  verifyGuestAsset(name: string, bytes: Buffer): void;
}

export function pinnedRiceboxArtifact(directory: string | undefined, expected: string | undefined): RiceboxArtifact {
  if (!directory || !expected) {
    throw new Error('WHY Ricebox artifact requires both WHY_RICEBOX_ARTIFACT and WHY_RICEBOX_MANIFEST_SHA256');
  }
  needSha(expected, 'manifest');
  const payload = at(realpathSync(directory), 'payload', true);
  const bytes = file(payload, 'manifest.json', expected, maxMetadata);
  const manifest = asObject(JSON.parse(bytes.toString('utf8')), 'manifest');
  if (manifest.schema !== 1 || manifest.version !== riceboxVersion) {
    throw new Error('WHY Ricebox artifact requires Ricebox ' + riceboxVersion + ' schema 1');
  }
  const guest = asObject(manifest.guest, 'guest');
  const worker = asObject(manifest.worker, 'worker');
  if (guest.directory !== 'guest') throw new Error('WHY Ricebox artifact requires the prepared guest directory');
  const root = at(payload, 'guest', true);
  const webrootSha256 = needSha(guest.webrootSha256, 'guest.webrootSha256');
  const mukSha256 = needSha(guest.mukSha256, 'guest.mukSha256');
  const indexSha256 = needSha(guest.indexSha256, 'guest.indexSha256');
  const rootSha256 = needSha(guest.rootSha256, 'guest.rootSha256');
  const about = JSON.parse(file(root, 'webroot.json', webrootSha256, maxMetadata).toString('utf8')) as About;
  const descriptor = releaseIndexAsset(about);
  if (about.name !== 'ricebox' || about.version !== riceboxVersion || about.sha256 !== rootSha256 || descriptor.sha256 !== indexSha256) {
    throw new Error('WHY Ricebox artifact: guest identity does not match its package');
  }
  file(root, descriptor.path, indexSha256, maxMetadata, descriptor.size);
  file(root, 'muk.json', mukSha256, maxMetadata);
  const pins = new Map([['webroot.json', webrootSha256], ['muk.json', mukSha256], [descriptor.path, indexSha256]]);

  if (worker.v !== 1 || !Array.isArray(worker.files) || worker.files.length > 512) {
    throw new Error('WHY Ricebox artifact: invalid published Worker manifest');
  }
  const profiles = worker.profiles;
  if (!Array.isArray(profiles) || profiles.length > 8 ||
      !profiles.every((profile: unknown) => typeof profile === 'string') ||
      new Set(profiles).size !== profiles.length || !profiles.includes(execProfile)) {
    throw new Error('WHY local package requires Ricebox Worker profile ' + execProfile);
  }
  const workers = new Map<string, Buffer>(), sources = new Set<string>();
  let workerBytes = 0;
  const workerFiles = worker.files.map((row: unknown) => {
    const {path, file: name, size, sha256} = asObject(row, 'worker file');
    if (typeof path !== 'string' || (path !== publishedWorkerPath && !cpuModulePath.test(path)) ||
        workers.has(path) || typeof name !== 'string' || name.startsWith('guest/') ||
        name === 'manifest.json' || sources.has(name) || typeof size !== 'number' ||
        !Number.isSafeInteger(size) || size <= 0 || size > maxWorkers - workerBytes) {
      throw new Error('WHY Ricebox artifact: invalid or duplicate published Worker file');
    }
    const hash = needSha(sha256, path);
    workers.set(path, file(payload, name, hash, maxWorkers - workerBytes, size));
    sources.add(name);
    workerBytes += size;
    return {path, size, sha256: hash};
  });
  if (!workers.has(publishedWorkerPath) || !workers.has(publishedCpuPath)) {
    throw new Error('WHY Ricebox artifact: published Worker and CPU entry are required');
  }
  return {guest: root, indexSha256, execProfile, workers,
    receipt: JSON.stringify({schema: 1, name: 'ricebox', version: riceboxVersion, manifestSha256: expected, execProfile,
      guest: {rootSha256, webrootSha256, mukSha256, indexSha256}, worker: {v: 1, profiles, files: workerFiles}}, null, 2) + '\n',
    verifyGuestAsset(name, body) {
      const hash = pins.get(name);
      if (hash && sha(body) !== hash) throw new Error('WHY Ricebox artifact: guest metadata changed: ' + name);
    },
  };
}
