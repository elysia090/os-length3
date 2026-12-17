// Wire format for translation bodies persisted by the distribution.
// Header words are big-endian. The cache owner authenticates the entire body.
const MAIN = 0x4c335431; // L3T1
export const MORE = 0x4c334d31; // L3M1

export interface CacheSegment { offset: number; bytes: Uint8Array }
interface Extra { base: number; bytes: Uint8Array }

export const madeBy = (translator: string, shared: boolean): string => `${translator.slice(0, 16)}-${shared ? 's' : 'u'}`;

function words(...values: number[]): Uint8Array<ArrayBuffer> {
  const bytes = new Uint8Array(4 * values.length);
  const view = new DataView(bytes.buffer);
  values.forEach((value, index) => view.setUint32(4 * index, value));
  return bytes;
}

/** Null marks segments embedded in the module; an empty list marks no detached data. */
export function packMain(wasm: Uint8Array, segments: readonly CacheSegment[] | null): Uint8Array[] {
  return [words(MAIN, segments ? segments.length : 0xffffffff),
    ...(segments ?? []).flatMap(s => [words(s.offset, s.bytes.length), s.bytes]),
    words(wasm.length), wasm];
}

export function packMore(list: readonly Extra[]): Uint8Array[] {
  return [words(MORE, list.length),
    ...list.flatMap(m => [words(m.base, m.bytes.length), m.bytes])];
}

export function unpackMore(body: Uint8Array): {base: number; bytes: Uint8Array<ArrayBuffer>}[] {
  const view = new DataView(body.buffer, body.byteOffset, body.byteLength);
  if (body.length < 8 || view.getUint32(0) !== MORE) return [];
  const list = [];
  for (let at = 8, left = view.getUint32(4); left > 0 && at + 8 <= body.length; left--) {
    const end = at + 8 + view.getUint32(at + 4);
    list.push({base: view.getUint32(at), bytes: body.slice(at + 8, end)});
    at = end;
  }
  return list;
}
