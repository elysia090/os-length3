// Prepare an already produced Wasm image. This transforms its memory initializer
// for a TSLinux guest; it never translates ELF, reads VFS, or changes grants.
import {frameInput, type Segment} from '../format/wasm-image.ts';

export function prepareImage(bytes:Uint8Array, {shared}:{shared:boolean}): {wasm:Uint8Array<ArrayBuffer>; segments:Segment[]|null} {
  if (!WebAssembly.validate(bytes as BufferSource)) throw new Error('ricebox: invalid Wasm artifact');
  const parts=frameInput(bytes,Infinity);
  const head=shared && parts.sharedHead ? parts.sharedHead : parts.head;
  const size=parts.code.reduce((n,p)=>n+p.byteLength,head.byteLength);
  const wasm=new Uint8Array(size);
  let at=0;
  for (const part of [head,...parts.code]) {wasm.set(part,at);at+=part.byteLength;}
  // The check Worker transfers buffers, not views. Different initializers may
  // be views into one input: give each an exact, independently movable owner.
  const segments=parts.segments.length ? parts.segments.map(({offset,bytes})=>
    ({offset,bytes:Uint8Array.from(bytes)})) : null;
  return {wasm,segments};
}
