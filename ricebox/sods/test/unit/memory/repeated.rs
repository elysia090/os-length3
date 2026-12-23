use super::*;
#[test]
fn disjoint_frame_allocations_copy_in_either_index_order() {
    use super::super::{READ, WRITE};
    use crate::memory::index::SpanIndex;
    for reverse_allocations in [false, true] {
        let mut m = Memory::default();
        let original: Vec<u8> = (0..PAGE).map(|i| (i * 3 + i / 7) as u8).collect();
        let (a, b) = if reverse_allocations {
            let dest = m.new_frame(&[0; PAGE]);
            (m.new_frame(&original), dest)
        } else {
            (m.new_frame(&original), m.new_frame(&[0; PAGE]))
        };
        let mut index = SpanIndex::new(16);
        m.map(0x1000, a, READ, &mut index).unwrap();
        m.map(0x2000, b, READ | WRITE, &mut index).unwrap();
        assert_eq!(m.repeated_move(0x1028, 0x2040, 4, true, 8, false), Ok(8));
        assert_eq!(&m.frame_bytes(b.slot)[36..68], &original[12..44]);
    }
}
#[test]
fn physical_aliases_are_evidence_not_virtual_distance() {
    use super::super::{EXECUTE, Memory, READ, WRITE};
    use crate::memory::index::SpanIndex;
    let mut memory = Memory::default();
    let mut watches = SpanIndex::new(32);
    let seed: Vec<u8> = (0..PAGE).map(|i| (i * 19 + i / 7) as u8).collect();
    let frame = memory.new_frame(&seed);
    // Source VA is much higher, but destination lies five bytes ahead in the *same* frame.
    memory.map(0x9000, frame, READ, &mut watches).unwrap();
    memory.map(0x1000, frame, READ | WRITE, &mut watches).unwrap();
    assert_eq!(memory.repeated_move(0x9010, 0x1015, 4, false, 32, false), Ok(32));
    let mut expected = seed.clone();
    for i in 0..32 {
        let p = 16 + 4 * i;
        let v: [u8; 4] = expected[p..p + 4].try_into().unwrap();
        expected[p + 5..p + 9].copy_from_slice(&v);
    }
    assert_eq!(memory.frame_bytes(frame.slot), expected);
    // An executable third alias is not admitted, even if source and destination are R/RW.
    memory.map(0x5000, frame, READ | EXECUTE, &mut watches).unwrap();
    let (_, source) = memory.fetch(0x5015).unwrap();
    let live = watches.insert(0x5015, 41, &[source]).unwrap();
    assert_eq!(memory.repeated_move(0x9010, 0x1015, 4, false, 32, false), Err(32));
    assert_eq!(watches.get(live), Some(41));
    assert_eq!(memory.frame_bytes(frame.slot), expected);
    memory.write(0x1015, 1, 0x42, &mut watches).unwrap();
    assert_eq!(watches.get(live), None);
}

#[test]
fn permissions_callback_and_logical_range_are_not_bulk_authority() {
    use super::super::{Memory, READ, WRITE};
    use crate::memory::index::SpanIndex;
    let mut mem = Memory::default();
    let mut index = SpanIndex::new(16);
    let frame = mem.new_frame(&[0; 4096]);
    mem.map(0x1000, frame, READ, &mut index).unwrap();
    assert_eq!(mem.repeated_move(0x1004, 0x1008, 4, false, 20, false), Err(1));
    mem.protect(0x1000, READ | WRITE, &mut index).unwrap();
    assert_eq!(mem.repeated_move(0x1004, 0x1008, 4, false, 20, true), Err(1));
    mem.address_range(0x1000, 16);
    assert_eq!(mem.repeated_move(0x1004, 0x1008, 4, false, 20, true), Ok(2));
    mem.address_hook(Some(42));
    assert_eq!(mem.repeated_move(0x1004, 0x1008, 4, false, 20, false), Err(1));
}
#[test]
fn unaligned_distance_has_eight_copies_not_256() {
    for back in [false, true] {
        let s: usize = if back { 2500 } else { 20 };
        let d = if back { s - 5 } else { s + 5 };
        let seed: Vec<u8> = (0..PAGE).map(|i| ((i * 23 + i / 7) & 255) as u8).collect();
        let mut observed = seed.clone();
        let mut reference = seed;
        for i in 0..256 {
            let (a, b) = if back { (s - 4 * i, d - 4 * i) } else { (s + 4 * i, d + 4 * i) };
            let src: [u8; 4] = reference[a..a + 4].try_into().unwrap();
            reference[b..b + 4].copy_from_slice(&src);
        }
        let mut work = Vec::new();
        expand(
            |read, write| {
                assert!(read.end <= write || write + read.len() <= read.start);
                work.push(read.len());
                observed.copy_within(read, write);
            },
            s,
            d,
            4,
            5,
            1024,
            back,
        );
        assert_eq!(work, [5, 10, 20, 40, 80, 160, 320, 389]);
        assert_eq!(observed, reference);
    }
}

#[test]
fn forecasting_a_counted_copy_neither_touches_sparse_data_nor_trusts_an_alias() {
    use crate::memory::index::SpanIndex;

    let mut m = Memory::default();
    let mut ix = SpanIndex::new(16);
    let base = 0x10000;
    let length = 20 * PAGE as u64;
    let frames = m.new_load_run(20, true);
    m.register_load_tail(base >> 12, &frames, READ | WRITE, base, base + length);
    m.address_range(base, length);
    let src = base + 2 * PAGE as u64;
    let dst = base + 18 * PAGE as u64;
    let bytes = 2 * PAGE as u64;
    assert!(m.stable_copy_prefix(src, dst, bytes, &ix));
    assert!(!m.stable_copy_prefix(src, dst, bytes + 1, &ix));
    assert!(!m.stable_copy_prefix(u64::MAX - 3, dst, bytes, &ix));
    assert_eq!(m.allocations[0].base.initialized(), 0);
    let alias = 0x80000;
    m.map(alias, frames[19], EXECUTE, &mut ix).unwrap();
    assert!(!m.stable_copy_prefix(src, dst, bytes, &ix));
    assert!(m.stable_copy_prefix(src, dst, PAGE as u64, &ix));
    assert_eq!(m.allocations[0].base.initialized(), 0);
}

#[test]
fn grouped_aliases_match_staged_and_alternating_loads_in_both_directions() {
    let seed = std::array::from_fn::<_, PAGE, _>(|i| ((i * 37 + i / 19) % 251) as u8);
    for part in [1usize, 2, 4, 8] {
        for words in 1..=8 {
            let width = part * words;
            for backwards in [false, true] {
                for alternating in [false, true] {
                    for distance in -(width as isize + 1)..=width as isize + 1 {
                        let src = PAGE / 2;
                        let dst = src.wrapping_add_signed(distance);
                        let request = Transfer::group(
                            Some(src as u64),
                            Some(dst as u64),
                            part,
                            words,
                            backwards,
                            7,
                            alternating,
                        );
                        let mut expected = seed;
                        let mut actual = seed;
                        let mut last = [0u64; 8];
                        for lap in 0..7 {
                            let mut staged = [0u8; 64];
                            let base = |at| if backwards { at - lap * width } else { at + lap * width };
                            for i in 0..words {
                                let slot = if backwards { words - 1 - i } else { i };
                                let offset = slot * part;
                                let load = base(src) + offset;
                                let store = base(dst) + offset;
                                let mut bytes = [0; 8];
                                bytes[..part].copy_from_slice(&expected[load..load + part]);
                                last[i] = u64::from_le_bytes(bytes);
                                if alternating {
                                    expected[store..store + part].copy_from_slice(&bytes[..part]);
                                } else {
                                    staged[offset..offset + part].copy_from_slice(&bytes[..part]);
                                }
                            }
                            if !alternating {
                                expected[base(dst)..base(dst) + width].copy_from_slice(&staged[..width]);
                            }
                        }
                        let progress = request.write(&mut actual, None);
                        assert_eq!(progress.count, 7);
                        assert!(
                            actual == expected,
                            "part={part} words={words} backwards={backwards} alternating={alternating} distance={distance}"
                        );
                        for i in 0..words {
                            assert_eq!(last[i], progress.word(i));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn identical_committed_reads_include_the_stopping_pair_in_both_directions() {
    let frame: Vec<_> = (0..PAGE).map(|i| (i * 13) as u8).collect();
    for backward in [false, true] {
        let start = if backward { PAGE - 4 } else { 0 };
        let request = Transfer::new(Some(start as u64), Some((start + PAGE) as u64), 4, backward, 500);
        for equal in [false, true] {
            let result = request.until(0, equal).read(&frame, Some(&frame));
            let count = if equal { 1 } else { 500 };
            assert_eq!(result.count, count);
            let step = 4 * (count - 1) as usize;
            let at = if backward { start - step } else { start + step };
            let last = u32::from_le_bytes(frame[at..at+4].try_into().unwrap());
            assert_eq!((result.last, result.extra[0]), (u64::from(last), u64::from(last)));
        }
    }
}
