use super::*;
#[test]
fn scalar_access_matches_bytewise_watchers_through_an_executable_alias() {
    fn run(
        width: usize,
        start: usize,
        bytewise: bool,
    ) -> (u64, Vec<Option<u32>>, crate::cache::InvalidationWork) {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(16);
        let frame = memory.new_frame(&[0x77; PAGE]);
        memory.map(0x1000, frame, READ | WRITE, &mut index).unwrap();
        memory
            .map(0x8000, frame, READ | EXECUTE, &mut index)
            .unwrap();
        let mut watches = Vec::new();
        for i in start.saturating_sub(1)..(start + 9).min(PAGE) {
            let pc = 0x8000 + i as u64;
            let source = memory.fetch(pc).unwrap().1;
            watches.push(index.insert(pc, i as u32, &[source]).unwrap());
        }
        let value = 0x80ff_0065_ab00_3394_u64;
        let at = 0x1000 + start as u64;
        if bytewise {
            for (i, &b) in value.to_le_bytes()[..width].iter().enumerate() {
                let src = memory.source(at + i as u64, WRITE).unwrap();
                index.write(src.frame, src.offset, 1);
                memory.frame_bytes_mut(src.frame)[src.offset as usize] = b;
            }
        } else {
            memory.write(at, width, value, &mut index).unwrap();
        }
        let result = memory.read(at, width).unwrap();
        let mut bytes = [0; 8];
        bytes[..width].copy_from_slice(&value.to_le_bytes()[..width]);
        assert_eq!(result, u64::from_le_bytes(bytes));
        let remaining = watches.into_iter().map(|h| index.get(h)).collect();
        (result, remaining, index.work())
    }
    for width in 0..=8 {
        for start in [0, 61, PAGE - width] {
            assert_eq!(run(width, start, false), run(width, start, true));
        }
    }
}

#[test]
fn scalar_store_authorizes_both_pages_before_invalidating_either() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    let page = m.new_frame(&[0x44; PAGE]);
    m.map(0x1000, page, READ | WRITE | EXECUTE, &mut index)
        .unwrap();
    let src = m.fetch(0x1fff).unwrap().1;
    let watched = index.insert(0x1fff, 7, &[src]).unwrap();
    for present in [false, true] {
        if present {
            let denied = m.new_frame(&[]);
            m.map(0x2000, denied, EXECUTE, &mut index).unwrap();
        }
        for prefix in 1..8 {
            let at = 0x2000 - prefix;
            let fault = |access| Fault {
                address: 0x2000,
                access,
                present,
            };
            assert_eq!(m.read(at, 8), Err(fault(READ)));
            assert_eq!(m.write(at, 8, 0, &mut index), Err(fault(WRITE)));
            assert_eq!(index.get(watched), Some(7));
            assert_eq!(m.read(0x1ff8, 8), Ok(0x4444_4444_4444_4444));
        }
    }
    m.protect(0x1000, READ, &mut index).unwrap();
    assert_eq!(
        m.write(0x1ff8, 8, 0, &mut index),
        Err(Fault {
            address: 0x1ff8,
            access: WRITE,
            present: true,
        })
    );
    assert_eq!(m.read(u64::MAX, 0), Ok(0));
    assert_eq!(m.write(u64::MAX, 0, 0, &mut index), Ok(()));
}

#[test]
fn resident_word_page_does_not_outlive_permissions_or_frame_binding() {
    let mut memory = Memory::default();
    let mut dependencies = SpanIndex::new(8);
    let address = 0x2000;
    let alias = 0x4000;
    let a = memory.new_frame(&55u64.to_le_bytes());
    memory.map(address, a, READ | WRITE, &mut dependencies).unwrap();
    memory.map(alias, a, READ | WRITE, &mut dependencies).unwrap();
    assert_eq!(memory.read(address, 8).unwrap(), 55);
    memory.write(alias, 8, 13, &mut dependencies).unwrap();
    assert_eq!(memory.read(address, 8).unwrap(), 13);
    memory.protect(address, WRITE, &mut dependencies).unwrap();
    assert_eq!(memory.read(address, 8), Err(Fault { address, access: READ, present: true }));
    let b = memory.new_frame(&27u64.to_le_bytes());
    memory.map(address, b, READ, &mut dependencies).unwrap();
    assert_eq!(memory.read(address, 8).unwrap(), 27);
    memory.unmap(address, &mut dependencies);
    assert_eq!(memory.read(address, 8), Err(Fault { address, access: READ, present: false }));
    assert_eq!(memory.read(alias, 8).unwrap(), 13);
}
