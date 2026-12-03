//! Go's PC table names functions whose addresses the runtime derives from
//! text offsets, including methods placed in an interface table at runtime.
use super::{Elf, Reader, PIE_BASE, R_X86_64_RELATIVE, SHF_ALLOC, SHT_RELA};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn function_starts(elf: &Elf, file: &Reader) -> Option<BTreeSet<u64>> {
    let section_size = u64::from(file.u16(58).ok()?);
    let section_count = u64::from(file.u16(60).ok()?);
    if section_size < 64 { return None; }
    let sections = file.bytes(file.u64(40).ok()?, section_size * section_count).ok()?;
    let section_headers = || sections.chunks_exact(section_size as usize).map(Reader);
    let names = section_headers().nth(file.u16(62).ok()? as usize)?;
    let names = file.bytes(names.u64(24).ok()?, names.u64(32).ok()?).ok()?;
    let section = section_headers().find(|s| {
        let name = s.u32(0).ok().and_then(|at| names.get(at as usize..));
        let allocated = s.u64(8).is_ok_and(|flags| flags & SHF_ALLOC != 0);
        allocated && name.is_some_and(|n| n.starts_with(b".gopclntab\0") || n.starts_with(b".data.rel.ro.gopclntab\0"))
    })?;
    let section_address = section.u64(16).ok()?;
    let table = Reader(file.bytes(section.u64(24).ok()?, section.u64(32).ok()?).ok()?);
    if table.bytes(0, 8).ok()? != [0xf1, 0xff, 0xff, 0xff, 0, 0, 1, 8] { return None; }
    let count = table.u64(8).ok()?;
    if count == 0 { return None; }
    let base = if elf.fixed { 0 } else { PIE_BASE };
    let pcln_offset = table.u64(64).ok()?;
    let pcln = Reader(table.0.get(usize::try_from(pcln_offset).ok()?..)?);
    let rows_size = count.checked_mul(8)?;
    let limit = u64::from(pcln.u32(rows_size).ok()?);
    let text = match table.u64(24).ok()? {
        0 => module_text(elf, file, section_headers(), section_address, pcln_offset, count, limit)?,
        text => text,
    }.checked_add(base)?;
    if limit == 0 || elf.code_at(text)?.len() < usize::try_from(limit).ok()? { return None; }
    pc_rows(&pcln, rows_size, text, limit)
}

fn pc_rows(pcln: &Reader, rows_size: u64, text: u64, limit: u64) -> Option<BTreeSet<u64>> {
    let mut starts = BTreeSet::new();
    for row in (0..rows_size).step_by(8) {
        let pc = pcln.u32(row).ok()?;
        let func = u64::from(pcln.u32(row + 4).ok()?);
        let pc = u64::from(pc);
        if pc >= limit || starts.last().is_some_and(|&previous| previous >= text + pc) ||
            func < rows_size + 4 || u64::from(pcln.u32(func).ok()?) != pc {
            return None;
        }
        starts.insert(text + pc);
    }
    Some(starts)
}

// An external linker can leave pcHeader.textStart empty. Use the ELF's own
// relocations for moduledata, checking both its table and text range.
fn module_text<'a>(elf: &Elf, file: &Reader, sections: impl Iterator<Item = Reader<'a>>,
                   header: u64, pcln_offset: u64, count: u64, limit: u64) -> Option<u64> {
    if elf.fixed { return None; }
    let mut relocated = BTreeMap::new();
    for section in sections {
        if section.u32(4).ok()? != SHT_RELA || section.u64(8).ok()? & SHF_ALLOC == 0 { continue; }
        let size = usize::try_from(section.u64(56).ok()?).ok()?;
        if size < 24 { return None; }
        let relas = file.bytes(section.u64(24).ok()?, section.u64(32).ok()?).ok()?;
        for row in relas.chunks_exact(size).map(Reader) {
            if row.u64(8).ok()? == u64::from(R_X86_64_RELATIVE) {
                relocated.insert(row.u64(0).ok()?, row.u64(16).ok()?);
            }
        }
    }
    let table = header.checked_add(pcln_offset)?;
    let length = count.checked_add(1)?;
    let mut candidates = relocated.iter().filter_map(|(&module, &target)| {
        if target != header { return None; }
        let field = |word: u64| relocated.get(&module.checked_add(word * 8)?).copied();
        // moduledata: pcHeader, five slices, ftab, findfunctab, minpc,
        // maxpc and text. ftab's pointer and length refer to the PC table.
        let text = field(22)?;
        if field(13)? != table || field(16)? != table || field(20)? != text ||
            field(21)? != text.checked_add(limit)? ||
            elf.read_u64(module.checked_add(PIE_BASE + 17 * 8)?)? != length {
            return None;
        }
        Some(text)
    });
    let text = candidates.next()?;
    candidates.all(|other| other == text).then_some(text)
}

#[cfg(test)]
#[test]
fn pc_entries_must_match_their_function_records() {
    let text = 0x400000;
    // Two (PC offset, record offset) pairs, the end PC, and each record's first word.
    let words = [0u32, 20, 0x20, 24, 0x40, 0, 0x20];
    let mut bytes: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    assert_eq!(pc_rows(&Reader(&bytes), 16, text, 0x40), Some(BTreeSet::from([text, text + 0x20])));
    bytes[24] = 0x30;
    assert!(pc_rows(&Reader(&bytes), 16, text, 0x40).is_none());
    assert!(pc_rows(&Reader(&bytes[..20]), 16, text, 0x40).is_none());
}
