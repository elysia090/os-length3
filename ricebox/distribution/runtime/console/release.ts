// The objects of a staged Linux capsule, each used only once it is what the pinned release says.
import {maxSystemObjectBytes, parseSystemRelease, systemObjects, type SystemAsset} from '../../format/system-release.ts';

const hex = async (bytes: BufferSource) => Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)), b => b.toString(16).padStart(2, '0')).join('');

export async function loadSystemRelease(release: URL, sha256: string, signal: AbortSignal) {
  async function get(url: URL, most: number, want: string, exact?: number) {
    const response = await fetch(url, {signal, redirect: 'error'});
    if (!response.ok) throw new Error(`Linux capsule: ${url.pathname.split('/').pop()} answered ${response.status}`);
    const bytes = new Uint8Array(await response.arrayBuffer());
    if (bytes.length > most || (exact !== undefined && bytes.length !== exact) || await hex(bytes) !== want)
      throw new Error('Linux capsule: not the object of the pinned release: ' + url.pathname.split('/').pop());
    return bytes;
  }
  const {objects, command, ramBytes} = parseSystemRelease(await get(release, 1 << 20, sha256));
  const one = ({file, bytes, sha256}: SystemAsset) => get(new URL(file, release), maxSystemObjectBytes, sha256, bytes);
  const [kernel, initramfs, compiler] = await Promise.all(systemObjects.map(name => one(objects[name])));
  return {kernel: kernel!, initramfs: initramfs!, compiler: compiler!, command, ramBytes};
}
