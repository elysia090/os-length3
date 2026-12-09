// The bytes and permissions of a Linux PT_LOAD; shared by detached inspection
// and genuine externally-serviced x86 execution. No relocation is applied here.
import {E, FsError} from '../fs.ts';
import type {InitialMappedRegion} from '../mapped-vm.ts';
import type {PlacedObject} from './dynamic-plan.ts';

const PAGE = 4096, PF_R = 4, PF_W = 2, PF_X = 1, PROT_R = 1, PROT_W = 2, PROT_X = 4;
const floor = (n: number): number => Math.floor(n / PAGE) * PAGE;
const ceil = (n: number): number => Math.ceil(n / PAGE) * PAGE;
export function loadRegions(object: PlacedObject, verify: () => void): InitialMappedRegion[] {
  const {node: file, mnt: mount} = object.source.at;
  let payload: Uint8Array;
  try { payload = file.share(); } finally { verify(); }
  if (payload.length !== file.size) throw new FsError(E.ACCES);

  return object.mappings.map((m): InitialMappedRegion => {
    const start = floor(m.at), end = ceil(m.at + m.memSize), offset = floor(m.offset);
    if (offset < 0 || m.offset + m.fileSize > payload.length || m.memSize < m.fileSize ||
        m.at - start !== m.offset - offset || start < object.start || end > object.end || end <= start)
      throw new FsError(E.NOEXEC);
    const prot = (m.flags & PF_R ? PROT_R : 0) | (m.flags & PF_W ? PROT_W : 0) | (m.flags & PF_X ? PROT_X : 0);
    if (prot & PROT_X && (prot !== (PROT_R | PROT_X) || !m.fileSize)) throw new FsError(E.NOEXEC);
    // Linux lays the file's aligned first page, including bytes before an
    // unaligned segment start. A segment with BSS ends its file image at
    // p_filesz; its partial tail and remaining full pages begin zero.
    const fileEnd = m.memSize > m.fileSize ? m.at + m.fileSize : ceil(m.at + m.fileSize);
    const writes = m.fileSize ? [{at: start, bytes: payload.subarray(offset, offset + fileEnd - start)}] : [];
    const row = {start, end, prot, writes};
    if (!(prot & PROT_X)) return {...row, kind: 'load-data'};
    return {...row, kind: 'load-text', text: {file, mount, source: object.grant, prot, private: true,
      text: {role: object.spec.role, bias: object.bias, address: m.at, offset: m.offset, length: m.fileSize}}};
  });
}
