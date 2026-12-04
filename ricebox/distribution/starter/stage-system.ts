// Materialize the authored system capsule; runLinux remains the only
// admission reader. No runtime compilation, OCI root, or fallback is staged.
import {closeSync, constants, fstatSync, lstatSync, openSync, readSync} from 'node:fs';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {decodeManifest} from '../../sods/system/artifact.mjs';
import {sha256} from '../host/node/hash.ts';
import {publishedWorkerPath, workerAssets} from '../format/worker-route.ts';
import {packedSystemWorker, packedSystemWorkerPin, systemManifestPath} from '../format/system-prompt-route.ts';

type Store = (name: string, bytes: Buffer) => void;
function sized(path: string, upper: number, exact?: number) {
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
const packaged = (name: string, upper: number) => sized(fileURLToPath(new URL('../../' + name, import.meta.url)), upper);

export function stageSystemRelease(root: string, releaseSha256: string, store: Store) {
  const manifest = sized(join(root, 'release.json'), 1 << 20);
  if (sha256(manifest) !== releaseSha256) throw new Error('System release does not match its trusted pin');
  const m = decodeManifest(manifest);
  store(systemManifestPath, manifest);
  for (const name of ['kernel', 'initramfs', 'vm', 'compiler', 'system'] as const) {
    const descriptor = m.objects[name];
    if (!descriptor) continue;
    const bytes = sized(join(root, descriptor.file), 1 << 28, descriptor.bytes);
    if (sha256(bytes) !== descriptor.sha256) throw new Error('System asset identity mismatch: ' + descriptor.file);
    for (let i = 0; i < descriptor.chunks.length; ++i) {
      const at = i * descriptor.chunkBytes;
      if (sha256(bytes.subarray(at, at + descriptor.chunkBytes)) !== descriptor.chunks[i])
        throw new Error('System asset extent identity mismatch: ' + descriptor.file);
    }
    store('ricebox/system/' + descriptor.file, bytes);
  }

  const worker = packaged(packedSystemWorker, 2 << 20);
  const workerPin = packaged(packedSystemWorkerPin, 128).toString('ascii').trim();
  if (sha256(worker) !== workerPin) throw new Error('System Prompt Worker does not match its package identity');
  store(publishedWorkerPath, worker);
  store(workerAssets + 'distribution/runtime/retire-worker.js', packaged('distribution/runtime/retire-worker.js', 1 << 20));
}
