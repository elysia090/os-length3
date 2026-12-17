// Linux exec's bounded, read-only description of a granted ELF object.
// It neither selects trusted files nor applies a relocation. The guest
// program or interpreter uses the original headers, table and relocation bytes.
export const DYNAMIC_FILE_LIMIT = 256 << 20;
export const DYNAMIC_ROLES = Object.freeze({main: true, interpreter: true, library: true});
export type ElfRole = keyof typeof DYNAMIC_ROLES;
export interface ElfLoadSegment {
  readonly offset: number; readonly vaddr: number; readonly fileSize: number; readonly memSize: number;
  readonly flags: number; readonly align: number;
}
export interface ElfLoadSpec {
  /** A static ET_EXEC is installed at its link addresses, never rebased. */
  readonly fixedAddress?: true;
  readonly role: ElfRole; readonly entry: number; readonly interpreter: string | null;
  readonly loads: readonly ElfLoadSegment[]; readonly phdr: number; readonly phent: 56; readonly phnum: number;
}
export class ElfObjectError extends Error {
  constructor(why: string) { super('Unsupported ELF object: ' + why); this.name = 'ElfObjectError'; }
}
const refuse = (why: string): never => { throw new ElfObjectError(why); };
const within = (at: number, n: number, size: number): boolean => at >= 0 && n >= 0 && at <= size && n <= size - at;
const PAGE = 4096, ADDRESS_END = 2 ** 32;
const typed = Object.getPrototypeOf(Uint8Array.prototype) as object;
const slot = (name: string) => Object.getOwnPropertyDescriptor(typed, name)!.get!;
const bufferSlot = slot('buffer'), offsetSlot = slot('byteOffset'), sizeSlot = slot('byteLength');
const ordinary = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'byteLength')!.get!;
function ordinaryView(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  if (!(bytes instanceof Uint8Array)) throw new TypeError('ELF bytes required');
  const buffer = bufferSlot.call(bytes) as ArrayBuffer;
  ordinary.call(buffer); // shared buffers may change during synchronous inspection
  return new Uint8Array(buffer, offsetSlot.call(bytes), sizeSlot.call(bytes));
}
function describe(input: Uint8Array, role: ElfRole, staticMain: boolean): ElfLoadSpec {
  if (!Object.hasOwn(DYNAMIC_ROLES, role)) throw new TypeError('Unknown ELF object role');
  const bytes = ordinaryView(input), size = bytes.byteLength;
  if (size < 64 || size > DYNAMIC_FILE_LIMIT) refuse('file size');
  const v = new DataView(bytes.buffer, bytes.byteOffset, size);
  const u16 = (at: number) => v.getUint16(at, true), u32 = (at: number) => v.getUint32(at, true);
  const word = (at: number, max = ADDRESS_END): number => {
    const n = v.getBigUint64(at, true);
    return n <= BigInt(max) ? Number(n) : refuse('offset or virtual span exceeds this address space');
  };
  const fixedAddress = staticMain && role === 'main' && u16(16) === 2;
  if (u32(0) !== 0x464c457f || bytes[4] !== 2 || bytes[5] !== 1 || bytes[6] !== 1 ||
      (!fixedAddress && u16(16) !== 3) || u16(18) !== 62 || u32(20) !== 1 || u16(52) !== 64 || u16(54) !== 56)
    refuse('unsupported little-endian AMD64 ELF class or role');
  const phoff = word(32), phnum = u16(56), phbytes = phnum * 56;
  if (!phnum || phnum === 0xffff || phoff < 64 || !within(phoff, phbytes, size)) refuse('program-header table');
  const loads: ElfLoadSegment[] = [];
  let phdr: number | undefined, dynamic: ElfLoadSegment | undefined, interp: ElfLoadSegment | undefined;
  let tls: ElfLoadSegment | undefined, declaredPhdr: ElfLoadSegment | undefined;
  for (let i = 0, at = phoff; i < phnum; ++i, at += 56) {
    const type = u32(at);
    if (type === 0x6474e551 && (u32(at + 4) & 1)) refuse('executable initial stack');
    if (type !== 1 && type !== 2 && type !== 3 && type !== 6 && type !== 7) continue;
    const r = Object.freeze({flags:u32(at + 4), offset:word(at + 8), vaddr:word(at + 16),
      fileSize:word(at + 32), memSize:word(at + 40), align:word(at + 48)});
    if ((r.fileSize && !within(r.offset, r.fileSize, size)) || r.fileSize > r.memSize ||
        !within(r.vaddr, r.memSize, ADDRESS_END)) refuse('segment bounds');
    if (type === 2) { if (dynamic) refuse('duplicate PT_DYNAMIC'); dynamic = r; continue; }
    if (type === 3) { if (interp) refuse('duplicate PT_INTERP'); interp = r; continue; }
    if (type === 6) { if (declaredPhdr) refuse('duplicate PT_PHDR'); declaredPhdr = r; continue; }
    if (r.align > 1 && (!Number.isInteger(Math.log2(r.align)) || (r.offset % r.align) !== (r.vaddr % r.align)))
      refuse('segment alignment');
    if (type === 7) { if (tls) refuse('duplicate PT_TLS'); tls = r; continue; }
    if (!r.memSize) continue;
    const prior = loads.at(-1);
    if (!(r.flags & 4) || (r.flags & ~7) || (r.flags & 3) === 3 || r.offset % PAGE !== r.vaddr % PAGE ||
        (prior && Math.ceil((prior.vaddr + prior.memSize) / PAGE) > Math.floor(r.vaddr / PAGE)) || loads.length >= 128)
      refuse('unordered, overlapping or unsupported PT_LOAD');
    loads.push(r);
    if (within(phoff - r.offset, phbytes, r.fileSize)) {
      if (phdr !== undefined) refuse('ambiguous program-header mapping');
      phdr = r.vaddr + phoff - r.offset;
    }
  }
  if (!loads.length || phdr === undefined) return refuse('missing mapped load metadata');
  if (fixedAddress && (interp || dynamic)) refuse('a fixed image must be statically linked');
  if (!fixedAddress && !dynamic) refuse('missing PT_DYNAMIC');
  if (declaredPhdr && (declaredPhdr.vaddr !== phdr || declaredPhdr.offset !== phoff || declaredPhdr.fileSize !== phbytes))
    refuse('PT_PHDR disagrees with the mapped header bytes');
  function fileBacked(row: ElfLoadSegment): boolean {
    return loads.some(r => within(row.vaddr - r.vaddr, row.fileSize, r.fileSize) && row.vaddr - r.vaddr === row.offset - r.offset);
  }
  if (tls && tls.fileSize && !fileBacked(tls)) refuse('unmapped TLS initialization bytes');
  let external = false, flags1: bigint | undefined;
  if (dynamic) {
    if (!fileBacked(dynamic) || !dynamic.fileSize || dynamic.fileSize % 16) refuse('unmapped/partial dynamic data');
    let terminated = false;
    for (let off = dynamic.offset, end = off + dynamic.fileSize; off < end; off += 16) {
      const tag = v.getBigUint64(off, true);
      if (!tag) { terminated = true; break; }
      // Each of these requires an external object; a static launch owns none.
      if (tag === 1n || tag === 0x7ffffffdn || tag === 0x7fffffffn) external = true;
      if (tag === 0x6ffffffbn) {
        if (flags1 !== undefined) refuse('duplicate DT_FLAGS_1');
        flags1 = v.getBigUint64(off + 8, true);
      }
    }
    if (!terminated) refuse('unterminated PT_DYNAMIC');
  }
  const pie = !!((flags1 ?? 0n) & 0x08000000n);
  if (role !== 'main' && pie) refuse('main executable used as a loader or library');
  const entry = role === 'library' ? 0 : word(24);
  if (role !== 'library' && !loads.some(r => r.flags === 5 && within(entry - r.vaddr, 1, r.fileSize)))
    refuse('entry outside file-backed RX');
  let interpreter: string | null = null;
  if (staticMain) {
    // Self-relocation is guest code. An interpreter or a needed DSO must not
    // enter a profile which has neither an interpreter nor library grants.
    if (role !== 'main' || interp || external || (!fixedAddress && !pie)) refuse('not a self-contained main executable');
  } else if (role === 'main') {
    if (!interp || interp.fileSize < 2 || interp.fileSize > PAGE || !fileBacked(interp)) return refuse('interpreter path');
    const path = bytes.subarray(interp.offset, interp.offset + interp.fileSize);
    if (path[0] !== 47 || path.at(-1) !== 0 || path.indexOf(0) !== path.length - 1) refuse('interpreter path');
    try { interpreter = new TextDecoder('utf-8', {fatal:true}).decode(path.subarray(0,-1)); }
    catch { refuse('interpreter path encoding'); }
  } else if (role === 'interpreter' && interp) refuse('recursive interpreter request');
  // A DSO may itself have an optional PT_INTERP (e.g. glibc); a library
  // admission does not resolve it and cannot select a process entry point.
  return Object.freeze({...(fixedAddress ? {fixedAddress:true as const} : {}), role, entry, interpreter, phdr, phent:56 as const, phnum, loads:Object.freeze(loads)});
}
export const describeDynamic = (input: Uint8Array, role: ElfRole): ElfLoadSpec => describe(input, role, false);
export const describeStaticMain = (input: Uint8Array): ElfLoadSpec => describe(input, 'main', true);

export interface ElfObjectReader {
  describeDynamic(elf: Uint8Array, role: ElfRole): ElfLoadSpec;
  notProgram(cause: unknown): boolean;
}
export const elfObjects: ElfObjectReader = Object.freeze({describeDynamic, notProgram: (cause:unknown) => cause instanceof ElfObjectError});
