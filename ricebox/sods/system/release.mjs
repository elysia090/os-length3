// The shared, transport-free format for an explicitly pinned system release.
export const releaseChunkBytes = 65536;
export const releaseObjects = Object.freeze(['kernel', 'initramfs', 'system', 'vm', 'compiler']);
const hashPattern = /^[a-f0-9]{64}$/;
export const isReleasePin = value => typeof value === 'string' && hashPattern.test(value);

export function decodeManifest(bytes) {
  const m = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes));
  if (!m || m.format !== 'linux-release-v1' || m.cpu !== 'x86-64-v2' ||
      !Number.isSafeInteger(m.ramBytes) || m.ramBytes < 67108864 ||
      m.ramBytes > 1073741824 || m.ramBytes % 4096 ||
      typeof m.command !== 'string' || m.command.includes('\0') ||
      new TextEncoder().encode(m.command).length > 3000)
    throw new Error('Unsupported Sods guest profile');
  for (const name of releaseObjects) {
    const o = m.objects?.[name];
    if (name === "system" && o === null) continue; // Initramfs-only machine.
    if (!o || o.file !== name + '.object' || !Number.isSafeInteger(o.bytes) ||
        o.bytes < (name === 'kernel' ? 4096 : 1) || o.bytes > 268435456 ||
        o.chunkBytes !== releaseChunkBytes || !isReleasePin(o.sha256) ||
        !Array.isArray(o.chunks) || o.chunks.length !== Math.ceil(o.bytes / releaseChunkBytes) ||
        !o.chunks.every(isReleasePin))
      throw new Error('Invalid Sods artifact descriptor: ' + name);
  }
  return m;
}
