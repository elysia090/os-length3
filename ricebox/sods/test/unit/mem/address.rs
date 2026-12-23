use super::*;
#[test]
fn contiguous_backing_is_page_sized_not_virtual_span_and_has_exact_range_authority() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let frames = memory.new_frame_run(&[&[1; PAGE], &[2; PAGE]]);
    let base = 0x1_0010_0000;
    for (i, frame) in frames.into_iter().enumerate() {
        memory
            .map(
                base + i as u64 * PAGE as u64,
                frame,
                READ | WRITE,
                &mut index,
            )
            .unwrap();
    }
    memory.address_range(base, 2 * PAGE as u64);
    assert_eq!(
        memory
            .allocations
            .iter()
            .map(|b| b.len())
            .sum::<usize>(),
        2 * PAGE
    );
    let view = memory.address_view();
    let pointer = view.resolve(base, 8192, READ).unwrap();
    assert_eq!(view.resolve(base + 4092, 8, READ), Some(pointer + 4092));
    memory
        .write(base + 4092, 8, 0x8877_6655_4433_2211, &mut index)
        .unwrap();
    assert_eq!(memory.read(base + 4092, 8).unwrap(), 0x8877_6655_4433_2211);
    memory.protect(base + 4096, READ, &mut index).unwrap();
    assert!(view.resolve(base + 4092, 8, WRITE).is_none());
    assert!(view.resolve(base + 4092, 8, READ).is_some());
    drop(memory);
    assert!(view.resolve(base, 8, READ).is_none());
}
#[test]
fn logical_mapping_boundaries_are_not_merged_by_physical_adjacency() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let frames = memory.new_frame_run(&[&[], &[]]);
    for (i, frame) in frames.into_iter().enumerate() {
        memory
            .map(i as u64 * 4096, frame, READ | WRITE, &mut index)
            .unwrap();
        memory.address_range(i as u64 * 4096, 4096);
    }
    let view = memory.address_view();
    assert!(view.resolve(4092, 8, READ).is_none());
    assert!(view.resolve(0, 4096, READ).is_some());
    assert!(view.resolve(4096, 4096, READ).is_some());
}
#[test]
fn an_operand_receipt_is_resolved_once_and_never_creates_write_permission() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let frame = memory.new_frame(&[0; 8]);
    memory.map(0, frame, READ, &mut index).unwrap();
    memory.address_range(0, 4096);
    let view = memory.address_view();
    memory.lookups.set(Some(LookupRequest {
        address: 0,
        length: 8,
        access: READ,
        resolved: None,
    }));
    assert!(view.resolve(0, 8, READ).is_some());
    assert!(view.resolve(0, 8, READ).is_none());
    assert!(memory.lookups.take().unwrap().resolved.is_some());
    memory.lookups.set(Some(LookupRequest {
        address: 0,
        length: 8,
        access: WRITE,
        resolved: None,
    }));
    assert!(view.resolve(0, 8, WRITE).is_none());
    assert!(memory.lookups.take().unwrap().resolved.is_none());
}
#[test]
fn anonymous_reservations_keep_page_identity_across_protect_unmap_and_replacement() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let base = 0x7_0000_0000;
    memory
        .anonymous(base, 3 * PAGE as u64, READ | WRITE, false, &mut index)
        .unwrap();
    let view = memory.address_view();
    assert!(view.resolve(base, 3 * PAGE as u64, READ).is_some());
    memory
        .write(base + 4092, 8, 0x1234_5678_90ab_cdef, &mut index)
        .unwrap();
    memory.protect(base + 4096, READ, &mut index).unwrap();
    assert!(view.resolve(base + 4092, 8, READ).is_some());
    assert!(view.resolve(base + 4092, 8, WRITE).is_none());
    memory
        .protect(base + 4096, READ | WRITE, &mut index)
        .unwrap();
    assert!(view.resolve(base + 4092, 8, WRITE).is_some());
    memory.unmap(base + 4096, &mut index);
    assert!(view.resolve(base + 4092, 8, READ).is_none());
    assert!(view.resolve(base + 8192, 4096, READ).is_some());
    memory
        .anonymous(base + 4096, 4096, READ | WRITE, false, &mut index)
        .unwrap();
    assert!(view.resolve(base + 4096, 4096, READ | WRITE).is_some());
    assert!(view.resolve(base + 4092, 8, READ).is_none());
    assert!(view.resolve(base + 8188, 8, READ).is_none());
    assert_eq!(memory.read(base + 4096, 8).unwrap(), 0);
    memory
        .anonymous(base, 3 * PAGE as u64, READ | WRITE, false, &mut index)
        .unwrap();
    assert!(view.resolve(base, 3 * PAGE as u64, READ | WRITE).is_some());
}
#[test]
fn growing_heap_preserves_bytes_and_reacquires_current_contiguous_backing() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let base = 0x6_0000_0000;
    let mut heap = memory
        .anonymous(base, 4096, READ | WRITE, true, &mut index)
        .unwrap();
    let view = memory.address_view();
    memory
        .write(base, 8, 0x1122_3344_5566_7788, &mut index)
        .unwrap();
    memory.lookups.set(Some(LookupRequest {
        address: base,
        length: 8,
        access: READ,
        resolved: None,
    }));
    assert!(view.resolve(base, 8, READ).is_some());
    memory
        .resize_anonymous(&mut heap, 8192, &mut index)
        .unwrap();
    assert!(memory.lookups.get().is_none());
    assert_eq!(memory.read(base, 8).unwrap(), 0x1122_3344_5566_7788);
    assert_eq!(memory.read(base + 4096, 8).unwrap(), 0);
    let pointer = memory.allocations[heap.allocation].read(8192).as_ptr() as usize;
    assert_eq!(view.resolve(base + 4092, 8, READ), Some(pointer + 4092));
    memory
        .write(base + 4092, 8, 0xfedc_ba98_7654_3210, &mut index)
        .unwrap();
    memory
        .resize_anonymous(&mut heap, 4096, &mut index)
        .unwrap();
    assert!(view.resolve(base + 4092, 8, READ).is_none());
    memory
        .anonymous(base + 0x10000, 4096, READ | WRITE, false, &mut index)
        .unwrap();
    memory.write(base + 0x10000, 8, 73, &mut index).unwrap();
    memory
        .resize_anonymous(&mut heap, 8192, &mut index)
        .unwrap();
    assert_eq!(memory.read(base + 4096, 8).unwrap(), 0);
    assert_eq!(memory.read(base + 0x10000, 8).unwrap(), 73);
    assert!(view.resolve(base + 4092, 8, WRITE).is_some());
    memory.resize_anonymous(&mut heap, 0, &mut index).unwrap();
    assert!(view.resolve(base, 8, READ).is_none());
    memory
        .resize_anonymous(&mut heap, 4096, &mut index)
        .unwrap();
    assert_eq!(memory.read(base, 8).unwrap(), 0);
}
#[test]
fn repeated_run_allocation_reuses_storage_and_retires_frame_handles() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let base = 0x7000_0000;
    for _ in 0..1000 {
        memory
            .anonymous(base, 4 * PAGE as u64, READ | WRITE, false, &mut index)
            .unwrap();
        let old = memory.maps.borrow().view(base >> 12).unwrap().frame;
        memory.write(base, 8, 123, &mut index).unwrap();
        for page in 0..4 {
            memory.unmap(base + page * PAGE as u64, &mut index);
        }
        assert!(memory.map(base, old, READ, &mut index).is_err());
    }
    assert_eq!(memory.frames.len(), 4);
    assert_eq!(memory.allocations.len(), 1);
    assert_eq!(memory.allocations[0].len(), 4 * PAGE);
    assert_eq!(memory.free_allocations.len(), 1);
    memory
        .anonymous(base, 4 * PAGE as u64, READ | WRITE, false, &mut index)
        .unwrap();
    assert_eq!(memory.read(base, 8).unwrap(), 0);
}
#[test]
fn distinct_subpage_elf_domains_do_not_admit_padding_or_cross_domain_words() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let frame = memory.new_frame(&[]);
    memory.map(4096, frame, READ | WRITE, &mut index).unwrap();
    memory.address_range(4104, 120);
    memory.address_range(4224, 128);
    let view = memory.address_view();
    assert!(view.resolve(4104, 120, READ).is_some());
    assert!(view.resolve(4224, 128, WRITE).is_some());
    assert!(view.resolve(4220, 8, READ).is_none());
    assert!(view.resolve(4096, 8, READ).is_none());
    assert!(view.resolve(4352, 8, WRITE).is_none());
    assert_eq!(memory.maps.borrow().get(&1).unwrap().ranges.len(), 2);
}
#[test]
fn increasing_and_decreasing_unreferenced_runs_do_not_accumulate_old_allocations() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let base = 0x7000_0000;
    for pages in (1..=128u64).chain((1..128).rev()) {
        memory
            .anonymous(base, pages * PAGE as u64, READ | WRITE, false, &mut index)
            .unwrap();
        assert_eq!(memory.read(base + pages * PAGE as u64 - 8, 8).unwrap(), 0);
        memory
            .write(base + pages * PAGE as u64 - 8, 8, 123, &mut index)
            .unwrap();
        for page in 0..pages {
            memory.unmap(base + page * PAGE as u64, &mut index);
        }
    }
    assert_eq!(memory.allocations.len(), 1);
    assert_eq!(memory.allocations[0].len(), 128 * PAGE);
    assert_eq!(memory.frames.len(), 128);
}
#[test]
fn payload_initialization_checks_the_owned_allocation_once_before_copying() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let frames = memory.new_frame_run(&[&[], &[], &[]]);
    for (n, frame) in frames.iter().enumerate() {
        memory
            .map(
                0x10000 + n as u64 * PAGE as u64,
                *frame,
                READ | WRITE,
                &mut index,
            )
            .unwrap();
    }
    let payload: Vec<_> = (0..9001).map(|i| (i * 17) as u8).collect();
    memory.initialize_payload(frames[0], 37, &payload).unwrap();
    for (i, byte) in payload.iter().enumerate() {
        assert_eq!(
            memory.read(0x10000 + 37 + i as u64, 1).unwrap(),
            *byte as u64
        );
    }
    assert_eq!(memory.read(0x10000 + 36, 1).unwrap(), 0);
    assert_eq!(
        memory.read(0x10000 + 37 + payload.len() as u64, 1).unwrap(),
        0
    );
    let allocation = memory.frames[frames[0].slot as usize].allocation;
    let before = memory.allocations[allocation].read(3 * PAGE).to_vec();
    assert!(
        memory
            .initialize_payload(frames[0], 3 * PAGE - 3, &[1; 4])
            .is_err()
    );
    assert!(
        memory
            .initialize_payload(frames[0], usize::MAX, &[1])
            .is_err()
    );
    assert_eq!(memory.allocations[allocation].read(3 * PAGE), before);
    for page in 0..3 {
        memory.unmap(0x10000 + page * PAGE as u64, &mut index);
    }
    assert!(memory.initialize_payload(frames[0], 0, &[1]).is_err());
    assert_eq!(memory.frame_work().copied, 9001);
}
#[test]
fn time_copy_commits_every_allowed_prefix_without_changing_other_bytes() {
    let expected: [u8; 16] = std::array::from_fn(|i| (i as u8).wrapping_mul(17));
    let base = 0x10000;
    for next_permissions in [None, Some(READ), Some(READ | WRITE)] {
        for prefix in 0..=16 {
            let mut memory = Memory::default();
            let mut index = SpanIndex::new(8);
            let first = memory.new_frame(&[0xa5; PAGE]);
            let second = memory.new_frame(&[0x79; PAGE]);
            memory.map(base, first, READ | WRITE, &mut index).unwrap();
            if let Some(permissions) = next_permissions {
                memory
                    .map(base + PAGE as u64, second, permissions, &mut index)
                    .unwrap();
            }
            let address = base + PAGE as u64 - prefix as u64;
            let result = memory.write_time(address, &expected, &mut index);
            let copied = if next_permissions == Some(READ | WRITE) {
                16
            } else {
                prefix
            };
            assert_eq!(result.is_ok(), copied == 16);
            let mut first_expected = [0xa5; PAGE];
            first_expected[PAGE - prefix..].copy_from_slice(&expected[..prefix]);
            assert_eq!(memory.frame_bytes(first.slot), first_expected);
            let mut second_expected = [0x79; PAGE];
            if copied == 16 {
                second_expected[..16 - prefix].copy_from_slice(&expected[prefix..]);
            }
            assert_eq!(memory.frame_bytes(second.slot), second_expected);
        }
    }
}

#[test]
fn a_ticket_follows_one_logical_buffer_across_independently_backed_pages() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(4);
    for base in [0, PAGE as u64] {
        let page = memory.new_frame(&[]);
        memory.map(base, page, READ | WRITE, &mut index).unwrap();
    }
    let begin = PAGE as u64 - 2;
    memory.address_range(begin, 5);
    assert_eq!(memory.ticket_prefix(begin, 20, READ), 5);
    assert!(memory.ticket_allows_copy(begin, 5, WRITE));
    memory.protect(PAGE as u64, READ, &mut index).unwrap();
    assert_eq!(memory.ticket_prefix(begin + 1, 4, WRITE), 1);
    assert!(memory.ticket_allows_copy(begin + 1, 1, WRITE));
    assert_eq!(memory.ticket_prefix(begin, 5, READ), 5);
}

#[test]
fn initial_extents_keep_byte_scope_and_revocation_on_a_shared_boundary_page() {
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    let page = PAGE as u64;
    let base = 0x220_000;
    let split = base + page + 17;
    let frames = memory.new_load_run(3, true);
    let left = memory.logical_range(base + 1, split);
    let right = memory.logical_range(split, base + 2 * page + 15);
    memory.install_load_extent(base >> 12, &frames[0..1], READ | WRITE,
        std::slice::from_ref(&left), &mut index, true).unwrap();
    memory.install_load_extent((base >> 12) + 1, &frames[1..2], READ | WRITE,
        &[left, right.clone()], &mut index, true).unwrap();
    memory.install_load_extent((base >> 12) + 2, &frames[2..3], READ | WRITE,
        &[right], &mut index, true).unwrap();
    let view = memory.address_view();
    assert!(view.resolve(base + 1, page + 16, WRITE).is_some());
    assert!(view.resolve(split, page - 2, READ).is_some());
    assert!(view.resolve(split - 1, 2, READ).is_none());
    assert!(view.resolve(base, 2, READ).is_none());
    assert_eq!(memory.read(split, 8), Ok(0)); // Deferred backing, not deferred publication.
    memory.write(split, 8, 0xcd, &mut index).unwrap();
    assert_eq!(memory.read(split, 8), Ok(0xcd));
    memory.protect(base + page, READ, &mut index).unwrap();
    assert!(view.resolve(split, 1, WRITE).is_none());
    assert_eq!(memory.read(split, 8), Ok(0xcd));
    assert!(view.resolve(base + 2 * page, 1, WRITE).is_some());
    memory.unmap(base + page, &mut index);
    assert!(view.resolve(split, 1, READ).is_none());
    assert!(view.resolve(base + 1, 1, WRITE).is_some());
    assert!(view.resolve(base + 2 * page, 1, READ).is_some());
    let replacement = memory.new_frame(&[0x99]);
    memory.map(base + page, replacement, READ, &mut index).unwrap();
    assert_eq!(memory.read(base + page, 1), Ok(0x99));
    assert!(memory.write(base + page, 1, 0xff, &mut index).is_err());
    assert!(view.resolve(split, 1, READ).is_none()); // Old byte scope did not revive.
    assert!(view.resolve(base + 2 * page, 1, READ).is_some());
}

#[test]
fn one_run_per_relevant_authority_change() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(32);
    let p = PAGE as u64;
    let base = 0x2000_0000;
    let count = 4096;
    let bytes = count * PAGE;
    m.anonymous(base, bytes as u64, READ | WRITE | EXECUTE, false, &mut index).unwrap();
    let spans = |m: &Memory, access| {
        let mut lengths = Vec::new();
        let result = m.visit_runs(base + 11, bytes - 14, access, |_, _, n| lengths.push(n));
        (lengths, result)
    };
    assert_eq!(spans(&m, READ), (vec![bytes - 14], Ok(())));
    assert_eq!(m.vacant(base, 7 * p, 1 << 47), Some(base + (count as u64).div_ceil(7) * 7 * p));
    let cut = base + 1024 * p;
    let last = base + bytes as u64;
    let watched = index.insert(base, 4, &[m.fetch(base + 99).unwrap().1]).unwrap();
    m.protect(cut, READ, &mut index).unwrap();
    assert_eq!(spans(&m, READ), (vec![bytes - 14], Ok(())));
    assert_eq!(spans(&m, WRITE), (vec![1024 * PAGE - 11],
        Err((1024 * PAGE - 11, Fault {address: cut, access: WRITE, present: true}))));
    assert_eq!(m.ticket_prefix(base + 1, bytes, WRITE), 1024 * PAGE - 1);
    assert_eq!(m.prefix(base + 1, bytes, WRITE), 1024 * PAGE - 1);
    assert!(m.address_view().resolve(base, bytes as u64, READ).is_some());
    assert!(m.address_view().resolve(base, bytes as u64, WRITE).is_none());
    let data = vec![0x55; 1025 * PAGE];
    assert!(m.write_bytes(base, &data, &mut index).is_err());
    assert_eq!(index.get(watched), Some(4));
    assert_eq!(m.read(base + 99, 1), Ok(0));
    m.protect(cut, READ | WRITE, &mut index).unwrap();
    m.write_bytes(base, &data, &mut index).unwrap();
    assert_eq!(index.get(watched), None);
    assert_eq!(m.bytes(base, data.len()).unwrap(), data);
    m.unmap(cut, &mut index);
    assert!(!m.covers(base, last));
    assert_eq!(m.vacant(base, p, last), Some(cut));
    assert_eq!(m.vacant(base, 2 * p, last), None);
    assert_eq!(m.check(base, bytes, READ), Err(Fault { address: cut, access: READ, present: false }));
    let frame = m.new_frame(&[42]);
    m.map(cut, frame, READ | WRITE, &mut index).unwrap();
    assert!(m.covers(base, last));
    assert_eq!(m.read(cut, 1), Ok(42));
    assert!(m.address_view().resolve(base, bytes as u64, READ).is_none());
    assert_eq!(m.ticket_prefix(base, bytes, READ), 1024 * PAGE);
    m.unmap_range(0, 1 << 47, &mut index);
    assert!(!m.overlaps(0, 1 << 47));
}

#[test]
fn occupied_runs_match_page_search_on_every_small_fragmented_layout() {
    const P: u64 = PAGE as u64;
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(4);
    // Gray order alternates insertions and removals with both neighbors.
    for k in 0u64..512 {
        let mask = k ^ (k >> 1);
        if k != 0 {
            let i = k.trailing_zeros();
            if mask & (1 << i) == 0 {
                m.unmap(u64::from(i) * P, &mut ix);
            } else {
                let frame = m.new_frame(&[]);
                m.map(u64::from(i) * P, frame, READ, &mut ix).unwrap();
            }
        }
        for lo in 0u64..10 {
            for hi in lo + 1..=10 {
                let step = hi - lo;
                let free = (lo..=10 - step).step_by(step as usize)
                    .find(|&a| (a..a + step).all(|i| mask & (1 << i) == 0));
                assert_eq!(m.vacant(lo * P, step * P, 10 * P), free.map(|p| p * P));
                assert_eq!(m.overlaps(lo * P, hi * P), (lo..hi).any(|i| mask & (1 << i) != 0));
                assert_eq!(m.covers(lo * P, hi * P), (lo..hi).all(|i| mask & (1 << i) != 0));
            }
        }
    }
}

#[test]
fn checks_follow_required_bits_across_rows_holes_and_the_address_limit() {
    const P: u64 = PAGE as u64;
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(16);
    m.anonymous(10 * P, 16 * P, READ | WRITE, false, &mut ix).unwrap();
    for i in 10..26 {
        m.protect(i * P, READ | if i % 2 == 0 { WRITE } else { EXECUTE }, &mut ix).unwrap();
    }
    let mut lengths = Vec::new();
    m.visit_runs(10 * P, 16 * PAGE, READ, |_, _, n| lengths.push(n)).unwrap();
    assert_eq!(lengths, [16 * PAGE]);
    assert_eq!(m.ticket_prefix(10 * P, 16 * PAGE, READ), 16 * PAGE);
    let compare = |m: &Memory, at, len| {
        for access in 0..=8 {
            let scalar = m.visit_runs(at, len, access, |_, _, _| {});
            assert_eq!(m.prefix(at, len, access), scalar.map_or_else(|(n, _)| n, |_| len));
            assert_eq!(m.check(at, len, access), scalar.map_err(|(_, e)| e));
        }
    };
    m.unmap(14 * P, &mut ix);
    m.unmap(21 * P, &mut ix);
    let f = m.new_frame(&[]);
    m.map(14 * P, f, READ, &mut ix).unwrap();
    m.map(u64::MAX - P + 1, f, READ, &mut ix).unwrap();
    compare(&m, u64::MAX - 4, 5);
    compare(&m, u64::MAX - 4, 6);
    for mask in [0, 7, READ, WRITE, READ | WRITE, EXECUTE] {
        m.protect_pages(12, 19, mask, &mut ix).unwrap();
        for page in 9..27 {
            for n in [0, 1, 8, PAGE, 2 * PAGE + 10, 16 * PAGE] {
                compare(&m, page * P + 4090, n);
            }
        }
    }
}

#[test]
fn range_protection_is_atomic_and_revokes_only_the_covered_mapping_ids() {
    const P: u64 = PAGE as u64;
    let mut m = Memory::default();
    let mut ix = SpanIndex::new(32);
    m.anonymous(2 * P, 10 * P, 7, false, &mut ix).unwrap();
    let f = m.new_frame(&[]);
    for page in [6, 20] {
        m.map(page * P, f, 7, &mut ix).unwrap();
    }
    let watched = [2, 3, 6, 10, 11, 20].map(|page| {
        let source = m.fetch(page * P).unwrap().1;
        let handle = ix.insert(page * P, page as u32, &[source]).unwrap();
        (page, source, handle)
    });
    let split = [m.fetch(3 * P - 1).unwrap().1, m.fetch(3 * P).unwrap().1];
    let h = ix.insert(3 * P - 1, 42, &split).unwrap();
    assert!(m.protect_pages(3, 13, 0, &mut ix).is_err());
    assert_eq!(m.check(2 * P, 10 * PAGE, 7), Ok(()));
    assert_eq!(ix.get(h), Some(42));
    for (page, _, handle) in watched { assert_eq!(ix.get(handle), Some(page as u32)); }
    m.protect_pages(3, 11, 7, &mut ix).unwrap();
    assert_eq!(ix.get(h), None);
    for (page, source, handle) in watched {
        assert_eq!(m.fetch(page * P).unwrap().1, source);
        assert_eq!(ix.get(handle), (!(3..11).contains(&page)).then_some(page as u32));
    }
}
