/** Wire format of a staged Linux capsule, independent of the machine that runs it. */
export const systemObjects = ['kernel', 'initramfs', 'system', 'vm', 'compiler'] as const;
type SystemObject = typeof systemObjects[number];
const sha256 = /^[a-f0-9]{64}$/;
const chunkBytes = 65536;
export const maxSystemObjectBytes = 1 << 28;

interface Extents {
  readonly file: string;
  readonly bytes: number;
  readonly sha256: string;
  readonly chunkBytes: number;
  readonly chunks: readonly string[];
}
interface SystemRelease {
  readonly command: string;
  readonly ramBytes: number;
  readonly objects: Readonly<Record<Exclude<SystemObject, 'system'>, Extents> & {system: Extents | null}>;
}

function record(value: unknown, keys: readonly string[]): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value) ||
      Object.keys(value).length !== keys.length || !keys.every(key => Object.hasOwn(value, key)))
    throw new Error('Invalid Linux capsule fields');
  return value as Record<string, unknown>;
}
function integer(value: unknown, upper = Number.MAX_SAFE_INTEGER): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 1 && value <= upper;
}
function extent(value: unknown, name: SystemObject): Extents {
  const e = record(value, ['file', 'bytes', 'sha256', 'chunkBytes', 'chunks']);
  if (e.file !== name + '.object' || !integer(e.bytes, maxSystemObjectBytes) ||
      typeof e.sha256 !== 'string' || !sha256.test(e.sha256) || e.chunkBytes !== chunkBytes ||
      !Array.isArray(e.chunks) || e.chunks.length !== Math.ceil(e.bytes / chunkBytes) ||
      !e.chunks.every((hash: unknown): hash is string => typeof hash === 'string' && sha256.test(hash)))
    throw new Error('Invalid Linux capsule object: ' + name);
  return {file: e.file, bytes: e.bytes, sha256: e.sha256, chunkBytes, chunks: e.chunks};
}

/** Decode only authenticated manifest bytes. The caller checks the pin and verifies each object. */
export function parseSystemRelease(bytes: Uint8Array): SystemRelease {
  const m = record(JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes)),
    ['format', 'cpu', 'ramBytes', 'command', 'objects']);
  if (m.format !== 'linux-release-v1' || m.cpu !== 'x86-64-v2' ||
      !integer(m.ramBytes) || m.ramBytes % chunkBytes !== 0 ||
      typeof m.command !== 'string' || m.command.includes('\0'))
    throw new Error('Invalid Linux capsule profile');
  const o = record(m.objects, systemObjects);
  return {command: m.command, ramBytes: m.ramBytes, objects: {
    kernel: extent(o.kernel, 'kernel'), initramfs: extent(o.initramfs, 'initramfs'),
    system: o.system === null ? null : extent(o.system, 'system'),
    vm: extent(o.vm, 'vm'), compiler: extent(o.compiler, 'compiler'),
  }};
}
