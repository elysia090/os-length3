// Linux initially maps private file pages and then anonymous BSS pages. The
// latter are not a continuation of the file VMA's p_flags. No relocation is
// applied here; the CPU still needs an exact immutable file-backed RX grant.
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

  const rows: InitialMappedRegion[] = [];
  for (const m of object.mappings) {
    const start = floor(m.at), end = ceil(m.at + m.memSize), offset = floor(m.offset);
    if (offset < 0 || (m.fileSize > 0 && m.offset + m.fileSize > payload.length) || m.memSize < m.fileSize ||
        m.at - start !== m.offset - offset || start < object.start || end > object.end || end <= start)
      throw new FsError(E.NOEXEC);
    const prot = (m.flags & PF_R ? PROT_R : 0) | (m.flags & PF_W ? PROT_W : 0) | (m.flags & PF_X ? PROT_X : 0);
    // RX padding is not independently authorized code; full executable BSS
    // would be anonymous RWX on x86 Linux and is outside this W^X profile.
    if ((prot & PROT_X) && (prot !== (PROT_R | PROT_X) || m.fileSize !== m.memSize)) throw new FsError(E.NOEXEC);

    const fileLimit = m.at + m.fileSize;
    const fileEnd = m.fileSize ? ceil(fileLimit) : start;
    if (m.fileSize) {
      // elf_load pads the final partial page through clear_user. A writable
      // tail is zero, but on a nonwritable VMA that clear may fail and Linux
      // retains the underlying file bytes (including bytes past p_filesz).
      const copyEnd = m.memSize > m.fileSize && (prot & PROT_W) ? fileLimit : fileEnd;
      const writes = [{at: start, bytes: payload.subarray(offset, offset + copyEnd - start)}];
      if (prot & PROT_X) {
        rows.push({start, end:fileEnd, prot, writes, kind:'load-text', text:{file, mount, source:object.grant, prot, private:true,
          text:{role:object.spec.role, bias:object.bias, address:m.at, offset:m.offset, length:m.fileSize}}});
      } else rows.push({start, end:fileEnd, prot, writes, kind:'load-data'});
    }
    // vm_brk_flags uses x86's ordinary read/write data flags. A pure BSS's
    // aligned first page is anonymous too, even if its ELF offset is beyond EOF.
    if (fileEnd < end) rows.push({start:fileEnd, end, prot:PROT_R | PROT_W, writes:[], kind:'load-data'});
  }
  return rows;
}
