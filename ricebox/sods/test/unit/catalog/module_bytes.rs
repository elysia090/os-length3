use super::*;
use std::hash::{BuildHasherDefault, Hasher};
#[derive(Default)]
struct Collision;
impl Hasher for Collision {
    fn write(&mut self, _: &[u8]) {}
    fn finish(&self) -> u64 {
        0
    }
}
fn insert<S: BuildHasher>(p: &mut Bytes<S>, bytes: &[u8], keep: bool) -> i32 {
    p.pending = bytes.to_vec();
    p.reserve(keep)
}
#[test]
fn full_bytes_even_under_forced_hash_collision() {
    let mut b: Bytes<BuildHasherDefault<Collision>> = Bytes::default();
    let a = insert(&mut b, &[1, 0, 7], true);
    let c = insert(&mut b, &[1, 0, 8], true);
    assert!(a > 0 && c > 0 && a != c);
    assert_eq!(insert(&mut b, &[1, 0, 7], false), a);
    b.pending = vec![1, 0, 8];
    assert!(!b.same(a));
    b.pending = vec![1, 0, 7];
    assert!(b.same(a));
    b.remove(a);
    b.remove(a);
    assert_eq!(b.stored, [1, 3]);
    assert_ne!(insert(&mut b, &[1, 0, 7], true), a);
}
#[test]
fn exported_transport_does_not_treat_absent_or_stale_ids_as_bytes() {
    assert!(module_input(0).is_null());
    assert!(!module_input(1).is_null());
    PROGRAMS.with_borrow_mut(|d| d.pending[0] = 37);
    let id = module_reserve(1);
    assert!(id > 0);
    assert!(!module_input(1).is_null());
    PROGRAMS.with_borrow_mut(|d| d.pending[0] = 37);
    assert_eq!(module_same(id), 1);
    module_release(id);
    assert!(!module_input(1).is_null());
    PROGRAMS.with_borrow_mut(|d| d.pending[0] = 37);
    assert_eq!(module_same(id), 0);
    module_release(id);
}
#[test]
fn capacity_does_not_block_join_or_uncached_work() {
    let mut b: Bytes = Bytes::default();
    let mut ids = Vec::new();
    for k in 0..4 {
        ids.push(insert(&mut b, &[k], false))
    }
    assert!(ids.iter().all(|i| *i < 0));
    assert_eq!(insert(&mut b, &[8], false), 0);
    assert_eq!(insert(&mut b, &[0], true), ids[0]);
    b.remove(ids[0]);
    assert!(insert(&mut b, &[8], false) < 0);
    let big = vec![0x41; TEMP_BYTES + 1];
    assert_eq!(insert(&mut b, &big, false), 0);
    assert!(insert(&mut b, &big, true) > 0);
    let mut t: Bytes = Bytes::default();
    for k in 0..STORED_COUNT {
        assert!(insert(&mut t, &k.to_le_bytes(), true) > 0)
    }
    assert!(insert(&mut t, b"after-cap", true) < 0);
    assert_eq!(t.stored[0], STORED_COUNT);
    assert_eq!(insert(&mut t, &0usize.to_le_bytes(), true), 1);
}
