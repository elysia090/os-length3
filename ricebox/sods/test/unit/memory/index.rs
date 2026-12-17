use super::*;
#[test]
fn wrap_retires_a_slot() {
    let mut s = SpanIndex::new(1);
    let old = s.new_slot(1, 3).unwrap();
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
fn empty_mapping_and_slot_growth_preserve_retirement_order() {
    let capacity = 8192;
    let mut index = SpanIndex::new(capacity);
    let byte = ByteSource { frame: 7, offset: 1, mapping: 9 };
    index.remap(byte.mapping);
    index.write(byte.frame, 0, 2);
    assert_eq!((index.slots.capacity(), index.scratch.capacity()), (0, 0));
    assert_eq!(index.write_generation, 2);
    let mut handles = Vec::with_capacity(capacity);
    for i in 0..capacity {
        let h = index.insert(40 + i as u64, i as u32, &[byte]).unwrap();
        assert_eq!((h.slot, h.generation), (i as u32, 1));
        handles.push(h);
    }
    assert_eq!(index.live(), capacity);
    assert_eq!(index.subscriptions(), capacity * 2);
    assert_eq!(index.work().evictions, 0);
    let last = index.insert(1, 27, &[byte]).unwrap();
    assert_eq!((last.slot, last.generation), (0, 2));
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
    assert_eq!((reused.slot, reused.generation), (1, 2));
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
