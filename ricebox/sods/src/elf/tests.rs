use super::{Elf, PT_LOAD};
use crate::find::{discover, discover_from, discover_seeded, discover_whole};
use std::collections::BTreeSet;

const TEXT: u64 = 0x400100;
const DATA_OFFSET: usize = 0x1003;
const DATA: u64 = 0x500000 + DATA_OFFSET as u64;

// A sectionless ELF: 16 independent RETs and a separate, deliberately unaligned
// read-only PT_LOAD. The final page of memory is zero-filled, not file data.
fn fixed_image(data_size: usize) -> Vec<u8> {
    fixed_image_with_text(data_size, 16)
}

fn fixed_image_with_text(data_size: usize, text_size: usize) -> Vec<u8> {
    let mut file = vec![0; DATA_OFFSET + data_size];
    file[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    for (at, value) in [(16, 2_u16), (18, 62), (52, 64), (54, 56), (56, 2)] {
        file[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    file[20..24].copy_from_slice(&1_u32.to_le_bytes());
    file[24..32].copy_from_slice(&TEXT.to_le_bytes());
    file[32..40].copy_from_slice(&64_u64.to_le_bytes());
    for (i, (flags, offset, vaddr, filesz, memsz)) in [
        (5_u32, 0x100_u64, TEXT, text_size as u64, text_size as u64),
        (4, DATA_OFFSET as u64, DATA, data_size as u64, data_size as u64 + 4096),
    ].into_iter().enumerate() {
        let p = 64 + 56 * i;
        file[p..p + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
        file[p + 4..p + 8].copy_from_slice(&flags.to_le_bytes());
        for (field, value) in [(8, offset), (16, vaddr), (32, filesz), (40, memsz), (48, 4096)] {
            file[p + field..p + field + 8].copy_from_slice(&value.to_le_bytes());
        }
    }
    file[0x100..0x100 + text_size].fill(0xc3);
    file
}

#[test]
fn only_whole_discovery_scans_fixed_data() {
    let size = 8 * 1024 * 1024 + 2;
    let mut file = fixed_image(size);
    let data = &mut file[DATA_OFFSET..];
    // The first word is unaligned, the last incomplete. The aligned entries
    // include an out-of-code value, a duplicate and candidates out of order.
    for (offset, pc) in [(0, TEXT + 3), (13, TEXT + 2), (21, TEXT + 16), (29, TEXT + 1), (size - 13, TEXT + 2)] {
        data[offset..offset + 8].copy_from_slice(&pc.to_le_bytes());
    }
    data[size - 5..].copy_from_slice(&(TEXT + 4).to_le_bytes()[..5]);

    let elf = Elf::parse_owned(file).unwrap();
    assert!(elf.data_pointers.get().is_none());
    assert!(!discover(&elf).entries.contains_key(&(TEXT + 1)));
    assert!(discover_seeded(&elf, &[TEXT + 5]).entries.contains_key(&(TEXT + 5)));
    assert!(discover_from(&elf, &[TEXT + 6], &BTreeSet::new()).entries.contains_key(&(TEXT + 6)));
    assert!(elf.data_pointers.get().is_none());

    let whole = discover_whole(&elf);
    assert_eq!(elf.data_pointers.get().unwrap(), &[TEXT + 1, TEXT + 2]);
    assert_eq!(whole.functions.iter().map(|f| f.start).collect::<Vec<_>>(), [TEXT, TEXT + 1, TEXT + 2]);
}

#[test]
fn static_pie_without_relocations_does_not_guess_pointers() {
    let mut file = fixed_image(24);
    file[16..18].copy_from_slice(&3_u16.to_le_bytes());
    let at = DATA_OFFSET + 5;
    file[at..at + 8].copy_from_slice(&(super::PIE_BASE + TEXT + 1).to_le_bytes());
    let elf = Elf::parse_owned(file).unwrap();
    assert!(elf.data_pointers.get().unwrap().is_empty());
    assert!(!discover_whole(&elf).entries.contains_key(&(super::PIE_BASE + TEXT + 1)));
}

#[test]
fn relative_tables_use_implicit_bases_then_newly_reached_references() {
    let mut file = fixed_image_with_text(16, 32);
    let base = DATA + 1;
    // Initially the start of the consecutive relocation slots is the only
    // base. The function called at TEXT+8 later introduces another at base+4.
    file[0x100..0x106].copy_from_slice(&[0xe8, 3, 0, 0, 0, 0xc3]);
    file[0x108..0x10b].copy_from_slice(&[0x48, 0x8d, 0x05]);
    file[0x10b..0x10f].copy_from_slice(&((base + 4 - (TEXT + 15)) as i32).to_le_bytes());
    for (offset, target) in [(1, TEXT + 18), (5, TEXT + 21)] {
        let value = (target as i64 - base as i64) as i32;
        file[DATA_OFFSET + offset..DATA_OFFSET + offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut elf = Elf::parse_owned(file).unwrap();
    elf.relative_slots = vec![base, base + 4];
    let entries = discover(&elf).entries;
    for offset in [0, 8, 18, 21, 25] {
        assert!(entries.contains_key(&(TEXT + offset)), "missing entry at offset {offset}");
    }
    assert!(!entries.contains_key(&(TEXT + 26)));
}
