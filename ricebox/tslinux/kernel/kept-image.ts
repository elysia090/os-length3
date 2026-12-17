// A kernel reads these authenticated cache bodies; the distribution writes them.
// Words are unsigned and big-endian. The main body is followed, optionally,
// by the leading consecutive records of a separate supplement body.
import type {Extra, Program} from './parts.ts';

export interface WholeImage {
  module: WebAssembly.Module;
  segments: Program['segments'];
  size: number;
}

export interface Taken extends WholeImage {
  more: Pick<Extra, 'base' | 'bytes' | 'module'>[];
}

const MAIN = 0x4c335431; // L3T1
const MORE = 0x4c334d31; // L3M1

const STARTS = 'sods.starts';

/** The bytes of an already validated module. Skip entire sections; take the
 * length, not a copy, of the first function-start table. */
function startSlots(bytes: Uint8Array): number {
  let at = 8;
  function u32(): number {
    let value = 0;
    for (let scale = 1; scale <= 0x10000000 && at < bytes.length; scale *= 128) {
      const octet = bytes[at++];
      value += (octet & 127) * scale;
      if (octet < 128) return value;
    }
    return -1;
  }
  while (at < bytes.length) {
    const kind = bytes[at++], length = u32(), end = at + length;
    if (length < 0 || end > bytes.length) return 0;
    if (kind === 0 && u32() === STARTS.length && at + STARTS.length <= end) {
      let i = 0;
      while (i < STARTS.length && bytes[at + i] === STARTS.charCodeAt(i)) i++;
      if (i === STARTS.length) return (end - at - i) / 8;
    }
    at = end;
  }
  return 0;
}

/** Keep and compile only modules which continue the preceding table. */
function supplements(main: Uint8Array, body: Uint8Array | null): Taken['more'] {
  const accepted: Taken['more'] = [];
  if (!body) return accepted;
  const view = new DataView(body.buffer, body.byteOffset, body.byteLength);
  if (body.byteLength < 8 || view.getUint32(0) !== MORE) return accepted;
  let previous = main, expected = 0, at = 8;
  for (let remaining = view.getUint32(4); remaining && at + 8 <= body.byteLength; remaining--) {
    expected += startSlots(previous);
    const base = view.getUint32(at);
    if (base !== expected) break;
    const end = at + 8 + view.getUint32(at + 4);
    const bytes = body.slice(at + 8, end);
    const module = new WebAssembly.Module(bytes);
    accepted.push({base, bytes, module});
    previous = bytes;
    at = end;
  }
  return accepted;
}

/** Reconstitute an authenticated main image and its compatible supplements. */
export function taken(main: Uint8Array<ArrayBuffer>, more: Uint8Array | null): Taken | null {
  const view = new DataView(main.buffer, main.byteOffset, main.byteLength);
  if (main.byteLength < 8 || view.getUint32(0) !== MAIN) return null;
  const count = view.getUint32(4), segments: WholeImage['segments'] = count === 0xffffffff ? null : [];
  let at = 8;
  if (segments) for (let i = 0; i < count; i++) {
    const offset = view.getUint32(at), end = at + 8 + view.getUint32(at + 4);
    segments.push({offset, bytes: main.slice(at + 8, end)});
    at = end;
  }
  // The Module synchronously consumes this view. Detached data segments above
  // must outlive the input, but we need not keep an extra copy of the module.
  const wasm = main.subarray(at + 4, at + 4 + view.getUint32(at));
  const module = new WebAssembly.Module(wasm);
  return {module, segments, size: wasm.byteLength, more: supplements(wasm, more)};
}
