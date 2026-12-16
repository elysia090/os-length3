use super::*;
#[test]
fn wrap_retires_a_slot() {
    let mut s = SpanIndex::new(1);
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
fn reserving_after_initial_mapping_keeps_events_and_placement_order() {
    let mut eager = SpanIndex::new(3);
    let mut late = SpanIndex::loading();
    let byte = ByteSource { frame: 7, offset: 1, mapping: 9 };
    for index in [&mut eager, &mut late] {
        index.remap(byte.mapping);
        index.write(byte.frame, 0, 2);
    }
    late.reserve_placements(3);
    assert_eq!(late.write_generation, eager.write_generation);
    assert_eq!(late.free, eager.free);
    let reserved = (late.slots.capacity(), late.free.capacity(), late.scratch.capacity());
    assert!(reserved.0 >= 3 && reserved.1 >= 3 && reserved.2 >= 3);
    let mut handles = Vec::new();
    for i in 0..7 {
        let h = eager.insert(40 + i, i as u32, &[byte]).unwrap();
        assert_eq!(late.insert(40 + i, i as u32, &[byte]), Some(h));
        handles.push(h);
        for &old in &handles {
            assert_eq!(late.get(old), eager.get(old));
        }
        assert_eq!(late.work(), eager.work());
    }
    assert_eq!(late.work().evictions, 4);
    for index in [&mut eager, &mut late] {
        index.remap(byte.mapping);
    }
    assert_eq!(late.work(), eager.work());
    assert_eq!(late.work().invalidated, 3);
    assert_eq!(late.free, eager.free);
    assert_eq!(reserved, (late.slots.capacity(), late.free.capacity(), late.scratch.capacity()));
    assert_eq!(late.insert(1, 9, &[byte]), eager.insert(1, 9, &[byte]));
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
