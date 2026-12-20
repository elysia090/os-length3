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
            let actual = run(width, start, false);
            let mut serial = run(width, start, true);
            // Both see the same bytes and remove the same watches. The
            // range walk visits each 64-byte line once, even across a seam.
            assert_eq!(serial.2.lines, width as u64);
            let lines = if width == 0 { 0 } else { (start % 64 + width).div_ceil(64) };
            serial.2.lines = lines as u64;
            assert_eq!(actual, serial);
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

#[test]
fn fresh_stack_backing_does_not_write_a_surviving_old_alias() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let stack = 0x1000;
    let alias = 0x8000;
    memory.install_stack(stack, 2, &mut index, Some(&|bytes| {
        bytes[15] = 0x42;
        bytes[PAGE] = 0x23;
    })).unwrap();
    let old = memory.maps.borrow().view(stack >> 12).unwrap().frame;
    memory.map(alias, old, READ | EXECUTE, &mut index).unwrap();
    memory.protect(stack, READ | WRITE | EXECUTE, &mut index).unwrap();
    let old_stack = index.insert(stack + 15, 1, &[memory.fetch(stack + 15).unwrap().1]).unwrap();
    let old_alias = index.insert(alias + 15, 2, &[memory.fetch(alias + 15).unwrap().1]).unwrap();
    let before = index.work();
    memory.install_stack(stack, 2, &mut index, Some(&|bytes| {
        bytes[15] = 0x17;
    })).unwrap();
    index.advance_unobserved_writes(1);
    assert_eq!(memory.read(stack + 15, 1), Ok(0x17));
    assert_eq!(memory.read(stack + PAGE as u64, 1), Ok(0));
    assert_eq!(memory.fetch(stack + 15), Err(Fault {
        address: stack + 15, access: EXECUTE, present: true,
    }));
    assert_eq!(memory.read(alias + 15, 1), Ok(0x42));
    assert_eq!(index.get(old_stack), None);
    assert_eq!(index.get(old_alias), Some(2));
    assert_eq!(index.work().invalidated, before.invalidated + 1);
    assert_eq!(index.work().watched_bytes, before.watched_bytes);
}

#[test]
fn resident_translations_keep_permissions_across_widths_and_expire_on_edits() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(4);
    let at = 0x1000;
    let collision = at + (TRANSLATIONS * PAGE) as u64;
    let a = m.new_frame(&[0x11; PAGE]);
    let b = m.new_frame(&[0x22; PAGE]);
    m.map(at, a, READ | WRITE, &mut index).unwrap();
    m.map(collision, b, READ | EXECUTE, &mut index).unwrap();
    for n in 1..=8 {
        m.write(at, n, u64::MAX, &mut index).unwrap();
        assert_eq!(m.read(at, n).unwrap(), u64::MAX >> (64 - 8 * n));
        assert!(m.fetch(at).is_err());
        assert_eq!(m.fetch(collision).unwrap().0, 0x22);
        assert!(m.write(collision, n, 0, &mut index).is_err());
    }
    m.protect(collision, WRITE, &mut index).unwrap();
    assert!(m.read(collision, 1).unwrap_err().present);
    assert!(m.fetch(collision).is_err());
    m.write(collision, 1, 0x33, &mut index).unwrap();
    m.map(at, b, READ | EXECUTE, &mut index).unwrap();
    assert_eq!(m.read(at, 2), Ok(0x2233));
    m.unmap(at, &mut index);
    assert!(!m.read(at, 1).unwrap_err().present);
}

#[test]
fn external_run_checks_are_ordered_and_stop_at_the_first_denied_byte() {
    #[derive(Default)]
    struct Probe(RefCell<Vec<(u64, u16, bool)>>);
    impl ExternalMemory for Probe {
        fn fetch(&self, _: u64) -> Result<(u8, ByteSource), Fault> { unreachable!() }
        fn read(&self, _: u64, _: &mut [u8]) -> Result<(), Fault> { unreachable!() }
        fn write(&self, _: u64, _: &[u8]) -> Result<(), Fault> { unreachable!() }
        fn permits(&self, _: u64, _: usize, _: u8) -> bool { unreachable!() }
        fn epoch(&self) -> u64 { 0 }
        fn authorized(&self, address: u64, s: ByteSource) -> bool {
            self.0.borrow_mut().push((address, s.offset, false));
            s.offset != 19
        }
        fn refetch(&self, address: u64, s: ByteSource) -> bool {
            self.0.borrow_mut().push((address, s.offset, true));
            s.offset != 18
        }
    }
    let p = Probe::default();
    let first = ByteSource { frame: 4, offset: 17, mapping: u32::MAX };
    assert!(!p.authorized_run(20, first, 5));
    assert_eq!(p.0.take(), [(20, 17, false), (21, 18, false), (22, 19, false)]);
    assert!(!p.refetch_run(20, first, 5));
    assert_eq!(p.0.take(), [(20, 17, true), (21, 18, true)]);
    assert!(!p.authorized_run(u64::MAX, first, 2));
    assert_eq!(p.0.take(), [(u64::MAX, 17, false)]);
    // Matching offsets and an unchanged epoch do not authorize a neighbour
    // for an owner whose checks are observable per byte.
    let mut memory = Memory::external(Box::new(p));
    assert!(memory.refetch(0, 17, first, 1));
    assert!(!memory.fetched(0, 17, first, 1));
    assert!(!memory.refetch(0, 18, ByteSource { offset: 18, ..first }, 1));
}

#[test]
fn a_multi_page_store_visits_once_per_page_and_checks_before_committing() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    for i in 0..4 {
        let frame = m.new_frame(&[0x55; PAGE]);
        m.map(i * PAGE as u64, frame, READ | WRITE | EXECUTE, &mut index).unwrap();
    }
    let mut pieces = Vec::new();
    let at = (PAGE - 1) as u64;
    let n = 2 * PAGE + 2;
    m.visit_pages(at, n, WRITE, |s, offset, count| pieces.push((s.offset, offset, count))).unwrap();
    assert_eq!(pieces, [(4095, 0, 1), (0, 1, PAGE), (0, PAGE + 1, PAGE), (0, 2 * PAGE + 1, 1)]);
    let live = index.insert(at, 1, &[m.fetch(at).unwrap().1]).unwrap();
    let last = (3 * PAGE) as u64;
    m.protect(last, READ, &mut index).unwrap();
    let err = Fault { address: last, access: WRITE, present: true };
    assert_eq!(m.check(at, n, WRITE), Err(err));
    assert_eq!(m.write_bytes(at, &vec![7; n], &mut index), Err(err));
    assert_eq!(m.bytes(at, n).unwrap(), vec![0x55; n]);
    assert_eq!(index.get(live), Some(1));
    m.protect(last, READ | WRITE, &mut index).unwrap();
    m.write_bytes(at, &vec![7; n], &mut index).unwrap();
    assert_eq!(m.bytes(at, n).unwrap(), vec![7; n]);
    assert_eq!(index.get(live), None);
    assert_eq!(m.read(at - 1, 1), Ok(0x55));
    assert_eq!(m.read(last + 1, 1), Ok(0x55));
}

#[test]
fn strided_pages_do_one_walk_per_committed_key_and_epoch() {
    use pages::{Page, PageWalk, Paged, SLOTS};
    struct Walk(Cell<usize>);
    impl PageWalk for Walk {
        fn resolve(
            &self, _: &mut [Page], _: &ExecutionClock, va: u64, access: u8, _: bool,
        ) -> Result<usize, Fault> {
            self.0.set(self.0.get() + 1);
            if access == WRITE {
                return Err(Fault { address: va, access, present: true });
            }
            Ok((va as usize / SLOTS / PAGE) * PAGE + va as usize % PAGE)
        }
    }

    for count in [2, SLOTS / 2, SLOTS] {
        let mut space = Paged::new(count * PAGE, Walk(Cell::new(0)));
        let access = |space: &mut Paged<Walk>, rounds: usize| {
            for offset in 0..rounds {
                for i in 0..count {
                    let va = (i * SLOTS * PAGE + offset) as u64;
                    assert_eq!(space.translate(va, READ, true), Ok(i * PAGE + offset));
                }
            }
        };
        access(&mut space, 128);
        assert_eq!(space.control.0.get(), count);
        space.invalidate();
        access(&mut space, 128);
        assert_eq!(space.control.0.get(), count * 2);
        // A different access, a probe or a fault never authorizes a commit.
        assert!(space.translate(0, WRITE, true).is_err());
        assert!(space.translate(0, WRITE, true).is_err());
        assert_eq!(space.translate(0, EXECUTE, false), Ok(0));
        assert_eq!(space.translate(0, EXECUTE, true), Ok(0));
        assert_eq!(space.control.0.get(), count * 2 + 4);
    }
}
