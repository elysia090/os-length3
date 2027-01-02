/** Wire format of a staged Linux capsule, independent of the machine that runs it. */
export const systemObjects = ['kernel', 'initramfs', 'compiler'] as const;
type SystemObject = typeof systemObjects[number];
const sha256 = /^[a-f0-9]{64}$/;
export const maxSystemObjectBytes = 1 << 28;

export interface SystemAsset {
  readonly file: string;
  readonly bytes: number;
  readonly sha256: string;
}
interface SystemRelease {
  readonly command: string;
  readonly ramBytes: number;
  readonly objects: Readonly<Record<SystemObject, SystemAsset>>;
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
function asset(value: unknown, name: SystemObject): SystemAsset {
  const e = record(value, ['file', 'bytes', 'sha256']);
  if (e.file !== name + '.object' || !integer(e.bytes, maxSystemObjectBytes) ||
      typeof e.sha256 !== 'string' || !sha256.test(e.sha256))
    throw new Error('Invalid Linux capsule object: ' + name);
  return {file: e.file, bytes: e.bytes, sha256: e.sha256};
}

/** Decode only authenticated manifest bytes. The caller checks the pin and verifies each object. */
export function parseSystemRelease(bytes: Uint8Array): SystemRelease {
  const m = record(JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes)),
    ['format', 'ramBytes', 'command', 'objects']);
  if (m.format !== 'linux-release-v2' ||
      !integer(m.ramBytes, 1 << 30) || m.ramBytes % 65536 !== 0 ||
      typeof m.command !== 'string' || m.command.includes('\0'))
    throw new Error('Invalid Linux capsule profile');
  const o = record(m.objects, systemObjects);
  return {command: m.command, ramBytes: m.ramBytes, objects: {
    kernel: asset(o.kernel, 'kernel'), initramfs: asset(o.initramfs, 'initramfs'), compiler: asset(o.compiler, 'compiler'),
  }};
}
