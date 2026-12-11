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
