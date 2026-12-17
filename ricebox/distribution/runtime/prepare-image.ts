// A monolithic published artifact uses the identical preparation as a
// framed one. Validate the original before detaching its initial writes.
import {joinImage, ownInitializers} from '../../host/wasm-image.ts';
import {frameInput, type Segment} from '../format/wasm-image.ts';

export function prepareImage(bytes:Uint8Array, {shared}:{shared:boolean}): {wasm:Uint8Array<ArrayBuffer>; segments:Segment[]|null} {
  if (!WebAssembly.validate(bytes as BufferSource)) throw new Error('ricebox: invalid Wasm artifact');
  const parts=frameInput(bytes,Infinity);
  return {wasm:joinImage(shared && parts.sharedHead ? parts.sharedHead : parts.head,parts.code),
    segments:parts.segments.length?ownInitializers(parts.segments):null};
}
