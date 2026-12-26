// The decoder of the packs (../decoder), a module without imports.
interface Decoder {
  memory: WebAssembly.Memory;
  allocate(bytes: number): number;
  release(at: number, bytes: number): void;
  decode(stored: number, length: number, out: number, size: number): number;
}
/** No file of a pack is larger. */
const LARGEST = 512 << 20;

export async function openDecoder(bytes: Uint8Array): Promise<(stored: Uint8Array, size: number) => Uint8Array<ArrayBuffer>> {
  const {instance} = await WebAssembly.instantiate(bytes as BufferSource), e = instance.exports as unknown as Decoder;
  return (stored, size) => {
    if (!Number.isSafeInteger(size) || size < 0 || size > LARGEST || !stored.length) throw new RangeError('root: invalid file size');
    const from = e.allocate(stored.length), to = e.allocate(size);
    try {
      if (!from || !to) throw new RangeError('root: no memory to expand a file');
      new Uint8Array(e.memory.buffer, from, stored.length).set(stored);
      if (e.decode(from, stored.length, to, size) !== 1) throw new Error('root: a file does not expand to its size');
      return new Uint8Array(e.memory.buffer, to, size).slice();
    } finally {
      if (from) e.release(from, stored.length);
      if (to) e.release(to, size);
    }
  };
}
