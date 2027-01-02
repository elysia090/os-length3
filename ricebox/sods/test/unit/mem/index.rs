use super::*;
#[test]
fn wrap_retires_a_slot() {
    let mut s = SpanIndex::new(1);
    let old = s.allocate(1, false).unwrap();
    s.remove(old.0, false);
    s.slots[0].generation = u32::MAX - 1;
    let h = s
        .insert(
            1,
            3,
            &[ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0,
            }],
        )
        .unwrap();
    s.invalidate(h);
    assert!(
        s.insert(
            1,
            3,
            &[ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0
            }]
        )
        .is_none()
    );
    assert_eq!(s.get(h), None);
}
#[test]
fn write_generation_wrap_is_exact() {
    let mut s = SpanIndex::new(2);
    let h = s
        .insert(
            1,
            3,
            &[ByteSource {
                frame: 0,
                offset: 0,
                mapping: 0,
            }],
        )
        .unwrap();
    s.write_generation = u64::MAX;
    s.write(0, 0, 1);
    assert_eq!(s.get(h), None);
    assert_eq!(s.work.invalidated, 1);
}

#[test]
fn outgrowing_a_hint_reserves_only_usable_placements() {
    let mut index = SpanIndex::new(8);
    index.reserve_starts(7);
    for pc in 0..8 {
        assert_eq!(index.allocate(pc, false).unwrap().0, pc as Id);
    }
    assert_eq!(index.slots.capacity(), index.capacity);
    assert!(index.scratch.capacity() >= index.capacity);
}

#[test]
fn empty_mapping_and_slot_growth_preserve_retirement_order() {
    let capacity = crate::exec::Engine::SPAN_CAPACITY;
    let mut index = SpanIndex::new(capacity);
    let byte = ByteSource { frame: 7, offset: 1, mapping: 9 };
    index.remap(byte.mapping);
    index.write(byte.frame, 0, 2);
    assert_eq!((index.slots.capacity(), index.scratch.capacity()), (0, 0));
    assert_eq!(index.write_generation, 2);
    let mut handles = Vec::with_capacity(capacity);
    for i in 0..capacity {
        let h = index.insert(40 + i as u64, i as u32, &[byte]).unwrap();
        assert_eq!((h.slot, h.generation.get()), (i as u32, 1));
        handles.push(h);
    }
    assert_eq!(index.live(), capacity);
    assert_eq!(index.subscriptions(), capacity * 2);
    assert_eq!(index.work().evictions, 0);
    let last = index.insert(1, 27, &[byte]).unwrap();
    assert_eq!((last.slot, last.generation.get()), (0, 2));
    assert_eq!(index.get(handles[0]), None);
    assert_eq!(index.work().evictions, 1);
    index.remap(byte.mapping);
    assert_eq!(index.live(), 0);
    assert_eq!(index.subscriptions(), 0);
    assert_eq!(index.work().invalidated, capacity as u64);
    assert!(handles.iter().all(|&h| index.get(h).is_none()));
    assert_eq!(index.get(last), None);
    // The remap walks newest to oldest and reuses the tail first.
    let reused = index.insert(1, 29, &[byte]).unwrap();
    assert_eq!((reused.slot, reused.generation.get()), (1, 2));
    assert_eq!(index.get(reused), Some(29));
}

#[test]
fn unobserved_write_batch_matches_every_byte_across_epoch_wrap() {
    let mut batched = SpanIndex::new(2);
    let mut serial = SpanIndex::new(2);
    let source = ByteSource { frame: 7, offset: 1, mapping: 9 };
    let first = batched.insert(1, 3, &[source]).unwrap();
    assert_eq!(serial.insert(1, 3, &[source]), Some(first));
    for index in [&mut batched, &mut serial] {
        index.write_generation = u64::MAX - 5;
    }
    batched.advance_unobserved_writes(16);
    for i in 0..16 { serial.write(8, i, 1); }
    assert_eq!(batched.write_generation, serial.write_generation);
    assert_eq!(batched.get(first), serial.get(first));
    batched.write(7, 1, 1);
    serial.write(7, 1, 1);
    assert_eq!(batched.work(), serial.work());
    assert_eq!(batched.get(first), None);
}

#[test]
fn only_observed_changes_revoke_a_published_code_page() {
    let mut ix = SpanIndex::new(3);
    let code = ByteSource { frame: 7, mapping: 8, offset: 12 };
    let other = ByteSource { frame: 9, mapping: 10, offset: 0 };
    let first = ix.insert_code_page(0x100c, code).unwrap();
    let second = ix.insert_code_page(0x2000, other).unwrap();
    assert!(ix.insert_code_page(0x3000, code).is_none()); // leave an ordinary slot
    for i in 0..32 {
        let a = ix.insert(0x4000 + u64::from(i), i, &[code]).unwrap();
        assert_eq!(ix.get(a), Some(i));
        assert!(ix.get(first).is_some());
        assert!(ix.get(second).is_some());
    }
    assert_eq!(ix.work().evictions, 31);
    assert_eq!(ix.work().invalidated, 0);
    // A real frame write invalidates the coarse lease even when it is
    // outside the exact ordinary instruction. A remap revokes separately.
    ix.write(code.frame, code.offset + 1, 1);
    assert_eq!(ix.get(first), None);
    assert_eq!(ix.pinned, 1);
    assert!(ix.get(second).is_some());
    ix.remap(other.mapping);
    assert_eq!(ix.get(second), None);
    assert_eq!(ix.pinned, 0);
    assert_eq!(ix.work().invalidated, 2);
    assert!(!ix.watches_frame(other.frame));
}

fn byte(mapping: u32) -> ByteSource {
    ByteSource { frame: 7, offset: 4, mapping }
}

#[test]
fn sparse_mapping_tokens_cost_one_entry_per_watched_mapping() {
    let mut index = SpanIndex::new(4);
    for m in [0, 1 << 31, u32::MAX - 1, u32::MAX] {
        index.insert(4, m, &[byte(m)]).unwrap();
    }
    assert_eq!((index.live(), index.maps.len()), (4, 4));
    index.remap(u32::MAX);
    assert_eq!((index.live(), index.maps.len()), (3, 3));
    let h = index.insert(8, 0, &[byte(0)]).unwrap();
    assert_eq!(index.maps.len(), 3);
    index.remap(0);
    assert_eq!(index.get(h), None);
    assert_eq!(index.live(), 2);
    index.write(7, 4, 1);
    assert_eq!((index.live(), index.maps.len(), index.subscriptions()), (0, 0, 0));
}

#[test]
fn a_full_ring_skips_at_most_four_recent_hits_and_keeps_other_handles() {
    let mut index = SpanIndex::new(8);
    let initial: Vec<_> = (0..8).map(|i| index.insert(i, 7, &[byte(i as u32)]).unwrap()).collect();
    for &h in &initial {
        assert_eq!(index.hit(h), Some(7));
    }
    let recycled = index.insert(10, 9, &[byte(9)]).unwrap();
    assert_eq!(recycled.slot, initial[4].slot);
    assert_ne!(recycled.generation, initial[4].generation);
    assert_eq!(index.hit(initial[4]), None);
    assert_eq!(index.get(recycled), Some(9));
    for (i, &h) in initial.iter().enumerate() {
        assert_eq!(index.get(h).is_some(), i != 4);
    }
    index.invalidate(initial[5]); // the hand
    index.invalidate(initial[2]); // middle
    index.invalidate(recycled);   // tail
    assert_eq!(index.live(), 5);
    for i in 0..40 {
        index.insert(i, 11, &[byte(11)]).unwrap();
    }
    assert_eq!(index.live(), 8);
    index.remap(11);
    assert_eq!((index.live(), index.clock.head), (0, NONE));
}

#[test]
fn moving_dependencies_preserves_watches_and_rejects_stale_generations() {
    let mut ix = SpanIndex::new(8);
    let memory = Memory::default();
    let ids: Vec<_> = (0..8).map(|i| ix.insert(i, 1, &[byte(i as u32)]).unwrap()).collect();
    ix.invalidate(ids[3]);
    assert_eq!(ix.hit(ids[4]), Some(1));
    assert!(ix.bind(&[ids[4], ids[3]], &memory).is_none());
    assert_eq!((ix.clock.len, ix.protected.len), (7, 0));
    let deps = [ids[4], ids[0], ids[5], ids[4], ids[7]];
    ix.bind(&deps, &memory).unwrap();
    ix.bind(&deps, &memory).unwrap();
    assert_eq!((ix.clock.len, ix.protected.len), (3, 4));
    let epoch = ix.code_epoch();
    for mapping in [0, 4, 7] {
        ix.remap(mapping);
        assert!(ix.get(ids[mapping as usize]).is_none());
        assert_eq!(ix.live(), ix.clock.len + ix.protected.len);
    }
    assert_eq!(ix.code_epoch(), epoch + 3);
    assert_eq!(ix.get(ids[5]), Some(1));
    ix.write(7, 4, 1);
    assert_eq!((ix.live(), ix.clock.len, ix.protected.len), (0, 0, 0));
    assert_eq!((ix.clock.head, ix.protected.head), (NONE, NONE));
    assert_eq!(ix.subscriptions(), 0);
}

#[test]
fn only_an_upper_half_placement_expires_upper_half_links() {
    let memory = Memory::default();
    let mut ix = SpanIndex::new(4);
    let source = |frame| ByteSource { frame, offset: 0, mapping: 0 };
    let low = ix.insert(0x1000, 0, &[source(1)]).unwrap();
    let high = ix.insert(crate::mem::UPPER_HALF, 0, &[source(2)]).unwrap();
    for h in [low, high] { ix.bind(&[h], &memory).unwrap(); }
    let seen = |ix: &SpanIndex| [true, false].map(|upper| SpanIndex::epoch_for(ix.code_epoch(), upper));
    let first = seen(&ix);
    ix.invalidate(low);
    let second = seen(&ix);
    assert_eq!(second[0], first[0]);
    assert_ne!(second[1], first[1]);
    ix.invalidate(high);
    let third = seen(&ix);
    assert_ne!(third[0], second[0]);
    assert_ne!(third[1], second[1]);
}

#[test]
fn a_protected_ring_alone_cannot_block_progress_or_displace_a_lease() {
    let mut ix = SpanIndex::new(5);
    let lease = ix.insert_code_page(0, byte(11)).unwrap();
    let memory = Memory::default();
    let deps: Vec<_> = (1..5).map(|i| ix.insert(i, 1, &[byte(10)]).unwrap()).collect();
    ix.hit(deps[2]).unwrap();
    ix.bind(&deps, &memory).unwrap();
    assert_eq!((ix.clock.len, ix.protected.len), (0, 4));
    for i in 0..2 {
        let newer = ix.insert(16 + i, 2, &[byte(12)]).unwrap();
        assert_eq!(ix.get(deps[i as usize]), None);
        assert_eq!(ix.get(newer), Some(2));
        assert!(ix.get(lease).is_some());
    }
    for i in 0..32 { ix.insert(18 + i, 3, &[byte(13)]).unwrap(); }
    assert_eq!((ix.clock.len, ix.protected.len), (2, 2));
    assert!(deps[2..].iter().all(|&h| ix.get(h).is_some()));
    ix.remap(10);
    assert_eq!(ix.protected.len, 0);
    assert!(ix.get(lease).is_some());
}

#[test]
fn fixed_leases_never_enter_the_replacement_ring() {
    let mut index = SpanIndex::new(4096);
    let leases: Vec<_> = (0..4095).map(|i| index.insert_code_page(i, byte(7)).unwrap()).collect();
    let mut h = index.insert(0, 42, &[byte(9)]).unwrap();
    for _ in 0..8192 {
        assert_eq!(index.hit(h), Some(42));
        assert_eq!(index.clock.head, h.slot);
        assert_eq!(index.slots[h.slot as usize].next, h.slot);
        let old = h;
        h = index.insert(0, 42, &[byte(9)]).unwrap();
        assert_eq!(index.get(old), None);
    }
    assert!(leases.iter().all(|&x| index.get(x).is_some()));
    assert_eq!(index.work().evictions, 8192);
    index.remap(7);
    assert_eq!((index.pinned, index.live()), (0, 1));
    index.write(7, 4, 1);
    assert_eq!((index.clock.head, index.live()), (NONE, 0));
}

#[test]
fn epoch_owner_keeps_the_exact_runs_without_local_reverse_links() {
    let mut ix = SpanIndex::with_watches(8, false);
    let a = byte(u32::MAX);
    let b = ByteSource { frame: 8, offset: 0, mapping: 300 };
    let data = [a, ByteSource { offset: 5, ..a }, b, b, a];
    let h = ix.insert(91, 12, &data).unwrap();
    assert_eq!((ix.members.live(), ix.overflow.live()), (0, 3));
    let mut observed = vec![];
    assert_eq!(ix.runs(h, |pc, s, n| { observed.push((pc, s, n)); true }), Some(12));
    assert_eq!(observed, [(91, a, 2), (93, b, 1), (94, b, 1), (95, a, 1)]);
    let mut count = 0;
    assert!(!ix.authorize(h, |pc, s| {
        assert_eq!(pc, 91 + count as u64);
        assert_eq!(data[count], s);
        count += 1;
        pc < 93
    }));
    assert_eq!(count, 3);
    assert!(ix.maps.is_empty());
    assert_eq!(ix.physical.shape(), (0, 0, 0, 0));
    assert!(ix.insert_code_page(91, a).is_none());
    ix.invalidate(h);
    assert_eq!((ix.subscriptions(), ix.members.live(), ix.overflow.live()), (0, 0, 0));
    for i in 0..1024 {
        ix.insert(i, 1, &[a]).unwrap();
    }
    assert_eq!((ix.members.live(), ix.overflow.live()), (0, 0));
    assert_eq!(ix.subscriptions(), 8);
    ix.clear_placements();
    ix.insert(91, 12, &data).unwrap();
    assert!(ix.maps.is_empty());
    assert_eq!(ix.physical.shape(), (0, 0, 0, 0));
}

#[test]
fn skipping_unwatched_frames_preserves_order_epoch_and_cross_page_revocations() {
    for start in [0, 1, 4095] {
        for pages in [1, 2, 7, 33, 1024] {
            let mut fast = SpanIndex::new(32);
            let mut exact = SpanIndex::new(32);
            let byte = |frame, offset| ByteSource { frame, offset, mapping: frame };
            let mut handles = Vec::new();
            for (i, bytes) in [vec![byte(8, 0)], vec![byte(10, 4095), byte(11, 0)],
                vec![byte(14, 0)], vec![byte(1032, 30)], vec![byte(64, 4095)]].iter().enumerate() {
                let h = fast.insert(0x1000 * i as u64, i as u32, bytes).unwrap();
                assert_eq!(exact.insert(0x1000 * i as u64, i as u32, bytes), Some(h));
                handles.push(h);
            }
            fast.write_generation = u64::MAX - 8193;
            exact.write_generation = fast.write_generation;
            let len = PAGE * pages + 3;
            fast.write_run(byte(8, start), len);
            let mut left = len;
            let mut offset = start;
            let mut frame = 8;
            while left > 0 {
                let n = left.min(PAGE - usize::from(offset));
                if !exact.advance_if_unwatched_frame(frame, n as u16) { exact.write(frame, offset, n); }
                left -= n;
                offset = 0;
                frame += 1;
            }
            assert_eq!(fast.write_generation, exact.write_generation);
            assert_eq!(fast.work(), exact.work());
            assert_eq!(fast.free, exact.free);
            for h in handles { assert_eq!(fast.get(h), exact.get(h)); }
        }
    }
}

#[test]
fn remap_run_matches_individual_remaps_including_wrap_and_the_last_id() {
    for count in [0u32, 1, 2, 5, 11, 20] {
        let first = u32::MAX - 19;
        let mut fast = SpanIndex::new(16);
        let mut scalar = SpanIndex::new(16);
        let byte = |mapping, offset| ByteSource { frame: 3, mapping, offset };
        let mut handles = Vec::new();
        for (i, bytes) in [vec![byte(first - 1, 0)], vec![byte(first, 1)],
            vec![byte(first + 3, 4095), byte(first + 4, 0)], vec![byte(u32::MAX, 42)]]
            .iter().enumerate() {
            let handle = fast.insert(16 * i as u64, i as u32, bytes).unwrap();
            assert_eq!(scalar.insert(16 * i as u64, i as u32, bytes), Some(handle));
            handles.push(handle);
        }
        fast.write_generation = u64::MAX - 2;
        scalar.write_generation = fast.write_generation;
        fast.remap_run(first, count);
        for i in 0..count { scalar.remap(first + i); }
        assert_eq!(fast.write_generation, scalar.write_generation);
        assert_eq!(fast.work(), scalar.work());
        assert_eq!(fast.free, scalar.free);
        assert_eq!(fast.maps, scalar.maps);
        for h in handles { assert_eq!(fast.get(h), scalar.get(h)); }
    }
}

#[test]
fn image_observation_is_page_local_and_never_renews_a_grant() {
    let mut ix = SpanIndex::with_watches(2, false);
    let head = ix.place_image(0x4104, 0x9104, 5, 2, 7).unwrap();
    let next = ix.on_page(head, 0x4106, 0x9106, 8, 4).unwrap();
    let physical = ByteSource { frame: 9, offset: 0x106, mapping: 0 };
    assert_eq!(ix.page_source(next, 0x4106), Some(physical));
    assert_eq!(ix.page_source(next, 0x5106), None);
    assert_eq!(ix.page_source(next, 0x4104), None);
    assert!(!ix.fetched(next, 8, &Memory::default()));
    assert!(ix.on_page(head, 0x4fff, 0x9fff, 9, 2).is_none());
    assert!(ix.on_page(head, 0x4106, 0x8106, 9, 1).is_none());
    ix.invalidate(head);
    assert!(ix.page_source(next, 0x4106).is_none());
}

#[test]
fn reserving_storage_preserves_live_handles_and_does_not_raise_the_limit() {
    let mut index = SpanIndex::new(777);
    let byte = ByteSource { frame: 3, mapping: 5, offset: 12 };
    let first = index.insert(0, 17, &[byte]).unwrap();
    let revision = index.revision();
    index.reserve_starts(usize::MAX);
    assert_eq!(index.get(first), Some(17));
    assert_eq!(index.revision(), revision);
    assert_eq!(index.live(), 1);
    let scratch = index.scratch.capacity();
    assert!(scratch >= 777);
    for i in 1..=777 {
        index.insert(i, 17, &[byte]).unwrap();
    }
    assert_eq!(index.live(), 777);
    assert_eq!(index.work().evictions, 1);
    assert_eq!(index.get(first), None);
    index.write(3, 12, 1);
    assert_eq!(index.live(), 0);
    assert_eq!(index.scratch.capacity(), scratch);
}
