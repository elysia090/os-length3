// A translation as it is kept between runs: written by whoever keeps it (a page: ricebox's runtime/root.ts; node:
// ricebox/distribution/verification/programs.ts), read back by a kernel through its keeper (../../../tslinux/kernel/keeper.ts), which checks each copy
// against the SHA-256 that seals it. These are the bodies.
//
//   main: 'L3T1', its data segments (count, or 0xffffffff when they are in the module, then offset, length and
//         bytes of each), the module's length and bytes
//   more: 'L3M1', how many modules, then each one's first table slot, length and bytes (Image.adopt)

import type {Segment, WholeImage} from './share.ts';

export const MAIN = 0x4c335431, MORE = 0x4c334d31;

/**
 * What a kept translation is good for, as a name: the translator that made it (`translator`, its SHA-256 in hex) and
 * whether its memory is shared between threads. One kept under another name is another's, and is never read for
 * this one: a translator rebuilt, or a host that shares memory where the last did not, starts again.
 */
export const madeBy = (translator: string, shared: boolean): string => `${translator.slice(0, 16)}-${shared ? 's' : 'u'}`;

/** A module of code reached later, as kept: its first table slot and bytes. */
export interface More { base: number; bytes: Uint8Array<ArrayBuffer> }
/** A kept translation, read: its module, its data segments (null: in the module), its size and its later code. */
export interface Taken extends WholeImage { more: {module: WebAssembly.Module; bytes: Uint8Array; base: number}[] }

/** Big-endian u32s, as each head and each size in the kept forms. */
function u32s(...xs: number[]): Uint8Array<ArrayBuffer> {
  const b = new Uint8Array(4 * xs.length), v = new DataView(b.buffer);
  xs.forEach((x, i) => v.setUint32(4 * i, x));
  return b;
}

/** 'L3T1' for a module and its data segments (null: they are in the module), as parts to be joined. */
export function packMain(wasm: Uint8Array, segments: Segment[] | null): Uint8Array[] {
  return [u32s(MAIN, segments ? segments.length : 0xffffffff), ...(segments ?? []).flatMap((s) => [u32s(s.offset, s.bytes.length), s.bytes]),
    u32s(wasm.length), wasm];
}

/** 'L3M1' for modules of code reached later, as parts to be joined. */
export function packMore(list: {bytes: Uint8Array; base: number}[]): Uint8Array[] {
  return [u32s(MORE, list.length), ...list.flatMap((m) => [u32s(m.base, m.bytes.length), m.bytes])];
}

/** Read each record header before its payload; a consumer can stop at the first slot it cannot use. */
function* moreRecords(body: Uint8Array) {
  const v = new DataView(body.buffer, body.byteOffset, body.byteLength);
  if (body.length < 8 || v.getUint32(0) !== MORE) return;
  for (let at = 8, k = v.getUint32(4); k > 0 && at + 8 <= body.length; k--) {
    const start = at + 8, end = start + v.getUint32(at + 4);
    yield {base: v.getUint32(at), start, end};
    at = end;
  }
}

/** The modules of an 'L3M1' body: [{base, bytes}], or [] if it is not one. */
export function unpackMore(body: Uint8Array): More[] {
  return Array.from(moreRecords(body), ({base, start, end}) => ({base, bytes: body.slice(start, end)}));
}

/** A kept translation's bodies (`main`, and `more` or null) compiled for a kernel; null when `main` is not 'L3T1'. */
export function taken(main: Uint8Array<ArrayBuffer>, more: Uint8Array | null): Taken | null {
  const v = new DataView(main.buffer, main.byteOffset, main.byteLength);
  if (main.length < 8 || v.getUint32(0) !== MAIN) return null;
  let at = 8;
  const count = v.getUint32(4), segments: Segment[] | null = count === 0xffffffff ? null : [];
  for (let k = segments ? count : 0; segments && k > 0; k--) {
    const offset = v.getUint32(at), len = v.getUint32(at + 4);
    segments.push({offset, bytes: main.slice(at + 8, at + 8 + len)});
    at += 8 + len;
  }
  const wasm = main.slice(at + 4, at + 4 + v.getUint32(at));
  // Compiled here and now (the kernel runs in a Worker, and waits for it): a compile handed to the engine's own
  // threads waits behind what they are busy with, a running program's code being optimized, often for far longer.
  const module = new WebAssembly.Module(wasm);
  // Only the modules that follow on from this one (each from the table slot the one before it ended at): what was
  // kept of code reached later from an earlier translation of the program (before it was consolidated) is not.
  let slots = (WebAssembly.Module.customSections(module, 'sods.starts')[0]?.byteLength ?? 0) / 8;
  const extras: Taken['more'] = [];
  if (more) for (const {base, start, end} of moreRecords(more)) {
    if (base !== slots) break;
    const bytes = more.slice(start, end);
    extras.push({base, bytes, module: new WebAssembly.Module(bytes)});
    slots += startsIn(bytes);
  }
  return {module, segments, size: wasm.length, more: extras};
}

/** How many functions a module of code reached later adds (its sods.starts section, read from its bytes). */
function startsIn(bytes: Uint8Array): number {
  const leb = (at: number): [number, number] => { let v = 0, shift = 0, b; do { b = bytes[at++]; v += (b & 0x7f) * 2 ** shift; shift += 7; } while (b & 0x80); return [v, at]; };
  const name = new TextEncoder().encode('sods.starts');
  for (let at = 8; at < bytes.length;) {
    const id = bytes[at];
    const [size, body] = leb(at + 1);
    if (id === 0) {
      const [n, p] = leb(body);
      if (n === name.length && name.every((c, k) => bytes[p + k] === c)) return (body + size - (p + n)) / 8;
    }
    at = body + size;
  }
  return 0;
}
