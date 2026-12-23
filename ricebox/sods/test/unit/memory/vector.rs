use super::*;

#[test]
fn vector_access_matches_full_block_through_a_watched_alias() {
    fn run(start: usize, vector: bool) -> (Vec<Option<u32>>, crate::memory::index::InvalidationWork) {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(32);
        let frame = memory.new_frame(&[0x55; PAGE]);
        memory.map(0x1000, frame, READ | WRITE, &mut index).unwrap();
        memory
            .map(0x8000, frame, READ | EXECUTE, &mut index)
            .unwrap();
        let mut watches = Vec::new();
        for i in start.saturating_sub(1)..(start + 17).min(PAGE) {
            let pc = 0x8000 + i as u64;
            let source = memory.fetch(pc).unwrap().1;
            watches.push(index.insert(pc, i as u32, &[source]).unwrap());
        }
        let bytes = core::array::from_fn(|i| (i as u8) * 17);
        let at = 0x1000 + start as u64;
        if vector {
            memory.write_vector(at, &bytes, &mut index).unwrap();
        } else {
            memory.write_block(at, &bytes, &mut index).unwrap();
        }
        assert_eq!(memory.block(at), Ok(bytes));
        assert_eq!(memory.read_vector(0x8000 + start as u64), Ok(bytes));
        (
            watches.into_iter().map(|h| index.get(h)).collect(),
            index.work(),
        )
    }

    for start in [0, 1, 56, 63, PAGE - 16] {
        assert_eq!(run(start, true), run(start, false));
    }
}

#[test]
fn vector_seams_validate_the_whole_operand_before_commit() {
    for split in 1..16 {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let first = memory.new_frame(&[0x11; PAGE]);
        memory
            .map(0x1000, first, READ | WRITE | EXECUTE, &mut index)
            .unwrap();
        let watched = index
            .insert(0x1fff, 9, &[memory.fetch(0x1fff).unwrap().1])
            .unwrap();
        let at = 0x2000 - split;
        let bytes = core::array::from_fn(|i| 0xff - (i as u8) * 13);
        for present in [false, true] {
            if present {
                let second = memory.new_frame(&[0x22; PAGE]);
                memory.map(0x2000, second, EXECUTE, &mut index).unwrap();
            }
            let fault = |access| Fault {
                address: 0x2000,
                access,
                present,
            };
            assert_eq!(memory.read_vector(at), Err(fault(READ)));
            let before = index.work();
            assert_eq!(
                memory.write_vector(at, &bytes, &mut index),
                Err(fault(WRITE))
            );
            assert_eq!(index.work(), before);
            assert_eq!(index.get(watched), Some(9));
            assert_eq!(memory.block(0x1ff0), Ok([0x11; 16]));
        }
        memory.protect(0x2000, READ | WRITE, &mut index).unwrap();
        let mut initial = [0x22; 16];
        initial[..split as usize].fill(0x11);
        assert_eq!(memory.read_vector(at), Ok(initial));
        memory.write_vector(at, &bytes, &mut index).unwrap();
        assert_eq!(index.get(watched), None);
        assert_eq!(memory.block(at), Ok(bytes));
        assert_eq!(memory.read_vector(at), Ok(bytes));
    }
}

#[test]
fn split_stores_match_bytewise_watch_order_through_aliases() {
    // Reuse freed slots to observe invalidation order as well as the final set.
    #[derive(Debug, PartialEq, Eq)]
    struct AfterStore {
        bytes: [u8; 18],
        live: Vec<Option<u32>>,
        recycled: Vec<crate::memory::index::SpanHandle>,
        work: crate::memory::index::InvalidationWork,
    }
    fn run(split: u64, same_frame: bool, watched: u8, vector: bool) -> AfterStore {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(64);
        let first = memory.new_frame(&[0x11; PAGE]);
        let second = if same_frame {
            first
        } else {
            memory.new_frame(&[0x22; PAGE])
        };
        for (base, frame) in [(0x1000, first), (0x2000, second)] {
            memory.map(base, frame, READ | WRITE, &mut index).unwrap();
            memory
                .map(base + 0x6000, frame, READ | EXECUTE, &mut index)
                .unwrap();
        }
        let at = 0x2000 - split;
        let pc = at + 0x6000;
        let fetch = |p| memory.fetch(p).unwrap().1;
        let mut handles = Vec::new();
        for p in pc - 1..=pc + 16 {
            let side = if p < 0x8000 { 1 } else { 2 };
            if watched & side != 0 {
                handles.push(index.insert(p, p as u32, &[fetch(p)]).unwrap());
            }
        }
        // A single placement can subscribe to both halves. Its first hit
        // must unlink even its second subscription before the next write.
        if watched & 4 != 0 {
            let pair = [fetch(0x7fff), fetch(0x8000)];
            handles.push(index.insert(0x7fff, 42, &pair).unwrap());
        }
        let bytes = std::array::from_fn(|i| (i as u8) + 1);
        if vector {
            memory.write_vector(at, &bytes, &mut index).unwrap();
        } else {
            memory.write_block(at, &bytes, &mut index).unwrap();
        }
        assert_eq!(memory.block(pc), Ok(bytes));
        let live = handles.into_iter().map(|h| index.get(h)).collect();
        let work = index.work();
        let source = memory.fetch(pc).unwrap().1;
        let recycled = (0..17)
            .map(|n| index.insert(pc, n, &[source]).unwrap())
            .collect();
        AfterStore {
            bytes: memory.block(at - 1).unwrap(),
            live,
            recycled,
            work,
        }
    }
    for split in 1..16 {
        for same in [false, true] {
            for watched in 0..8 {
                assert_eq!(
                    run(split, same, watched, true),
                    run(split, same, watched, false)
                );
            }
        }
    }
}

#[test]
fn split_store_checks_first_page_before_address_wrap() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(4);
    let frame = memory.new_frame(&[0x33; PAGE]);
    let base = u64::MAX - (PAGE - 1) as u64;
    memory.map(base, frame, READ, &mut index).unwrap();
    for present in [true, false] {
        if !present {
            memory.protect(base, READ | WRITE, &mut index).unwrap();
        }
        for split in 1..16 {
            let address = u64::MAX - (split - 1);
            let before = index.work();
            assert_eq!(
                memory.write_vector(address, &[0x44; 16], &mut index),
                Err(Fault {
                    address,
                    access: WRITE,
                    present
                })
            );
            assert_eq!(index.work(), before);
            assert_eq!(memory.block(u64::MAX - 15), Ok([0x33; 16]));
        }
    }
}
