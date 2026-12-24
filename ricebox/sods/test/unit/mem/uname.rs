use super::*;

#[test]
fn every_seam_preserves_bytes_and_watches_up_to_the_first_denial() {
    let record: [u8; 390] = core::array::from_fn(|i| (i % 127) as u8);
    for available in 0..=record.len() {
        for second in [None, Some(READ), Some(WRITE), Some(READ | WRITE)] {
            let mut m = Memory::default();
            let mut ix = SpanIndex::new(4);
            let first = m.new_frame(&[0xa5; PAGE]);
            let next = m.new_frame(&[0xa5; PAGE]);
            m.map(0x1000, first, READ | WRITE, &mut ix).unwrap();
            if let Some(p) = second {
                m.map(0x2000, next, p, &mut ix).unwrap();
            }
            // Watch the physical bytes via independent execute-only aliases.
            m.map(0x8000, first, EXECUTE, &mut ix).unwrap();
            m.map(0x9000, next, EXECUTE, &mut ix).unwrap();
            let start = 0x9000 - available as u64;
            let mut watch = |pc| {
                let src = m.fetch(pc).unwrap().1;
                ix.insert(pc, 1, &[src]).unwrap()
            };
            let before = watch(start - 1);
            let head = watch(start);
            let tail = watch(0x9000);
            let after = watch(start + record.len() as u64);
            let full = available == record.len() || second.unwrap_or(0) & WRITE != 0;
            let count = if full { record.len() } else { available };
            let result = m.copy_to_user(start - 0x7000, &record, &mut ix);
            if full {
                assert_eq!(result, Ok(()));
            } else {
                assert_eq!(
                    result,
                    Err(Fault {
                        address: 0x2000,
                        access: WRITE,
                        present: second.is_some(),
                    })
                );
            }
            assert_eq!(ix.get(before), Some(1));
            assert_eq!(ix.get(head).is_none(), count != 0);
            assert_eq!(ix.get(tail).is_none(), count > available);
            assert_eq!(ix.get(after), Some(1));
            assert_eq!(m.fetch(start - 1).unwrap().0, 0xa5);
            for i in 0..=record.len() {
                let expected = if i < count { record[i] } else { 0xa5 };
                assert_eq!(m.fetch(start + i as u64).unwrap().0, expected);
            }
        }
    }
}

#[test]
fn a_resident_copy_stops_before_the_linux_guard_even_if_it_has_a_mapping() {
    use crate::system::linux::syscalls::USER_END;
    for n in [0usize, 1, 389, 390] {
        let mut ix = SpanIndex::new(2);
        let mut m = Memory::default();
        let first = m.new_frame(&[0xa5; PAGE]);
        let guard = m.new_frame(&[0x66; PAGE]);
        m.map(USER_END - PAGE as u64, first, READ | WRITE, &mut ix)
            .unwrap();
        m.map(USER_END, guard, READ | WRITE, &mut ix).unwrap();
        m.map(u64::MAX - 4095, guard, READ | WRITE, &mut ix)
            .unwrap();
        m.map(0, first, READ | WRITE, &mut ix).unwrap();
        let actual = m.copy_to_user(USER_END - n as u64, &[7; 390], &mut ix);
        if n == 390 {
            assert_eq!(actual, Ok(()));
        } else {
            assert_eq!(
                actual,
                Err(Fault {
                    address: USER_END,
                    access: WRITE,
                    present: false,
                })
            );
        }
        assert!(m.copy_to_user(u64::MAX, &[3; 390], &mut ix).is_err());
        let mut expected = [0xa5; PAGE];
        expected[PAGE - n..].fill(7);
        assert_eq!(m.block::<PAGE>(0), Ok(expected));
        assert_eq!(m.block::<PAGE>(USER_END), Ok([0x66; PAGE]));
    }
}

#[test]
fn an_external_owner_keeps_its_one_complete_request() {
    struct Owner(Rc<std::cell::Cell<usize>>);

    impl ExternalMemory for Owner {
        fn read(&self, _: u64, _: &mut [u8]) -> Result<(), Fault> {
            unreachable!()
        }
        fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
            self.0.set(self.0.get() + 1);
            assert_eq!(address, 4095);
            assert_eq!(bytes, &[0x42; 390]);
            Err(Fault {
                address,
                access: WRITE,
                present: false,
            })
        }
        fn permits(&self, _: u64, _: usize, _: u8) -> bool {
            unreachable!()
        }
        fn fetch(&self, _: u64) -> Result<(u8, ByteSource), Fault> {
            unreachable!()
        }
        fn epoch(&self) -> u64 {
            0
        }
        fn authorized(&self, _: u64, _: ByteSource) -> bool {
            unreachable!()
        }
    }
    let calls = Rc::new(std::cell::Cell::new(0));
    let mut m = Memory::external(Box::new(Owner(calls.clone())));
    let mut ix = SpanIndex::new(1);
    assert!(m.copy_to_user(4095, &[0x42; 390], &mut ix).is_err());
    assert_eq!(calls.get(), 1);
}
