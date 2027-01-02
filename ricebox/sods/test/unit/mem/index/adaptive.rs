use super::*;
#[test]
fn adaptive_replaces_then_promotes_on_seventeenth_distinct_key(){
    for stride in [1,4096]{
        let mut r=RelImage::<u64>::new_adaptive(100_000);
        for i in 0..16 {assert!(r.set(i*stride,u64::from(i)));}
        for it in 0..300 {assert!(r.set(3*stride,it));}
        assert_eq!(r.get(3*stride),Some(299));
        assert!(!r.set(100_000,11));assert_eq!(r.get(100_000),None);
        assert_eq!(r.allocated_pages(),0);assert_eq!(r.pages.capacity(),0);assert!(r.pages.is_empty());
        assert!(r.set(16*stride,16));assert!(!r.pages.is_empty());
        for i in 0..=16 {assert_eq!(r.get(i*stride),Some(if i==3{299}else{u64::from(i)}));}
        assert_eq!(r.allocated_pages(),if stride==1 {1}else{17});
    }
}
#[test]
fn public_leaf_count_and_unsigned_limits(){
    let mut r=RelImage::new(100000);r.set(4095,7);r.set(4096,9);assert_eq!(r.allocated_pages(),2);
    let mut m=RelImage::new_adaptive(u32::MAX);
    assert!(m.set(u32::MAX-1,9));assert_eq!(m.get(u32::MAX-1),Some(9));assert!(!m.set(u32::MAX,4));
    for i in 0..16{assert!(m.set(i,i));} assert_eq!(m.get(u32::MAX-1),Some(9));assert_eq!(m.allocated_pages(),2);
    let mut z=RelImage::new_adaptive(0);assert!(!z.set(0,99));assert_eq!(z.get(0),None);
}

#[test]
fn a_large_window_materializes_only_visited_directories() {
    let mut r = RelImage::new_adaptive(u32::MAX);
    for k in 0..16 { assert!(r.set(k, k)); }
    for key in [0x3fffff, 0x400000, 0x400fff, 0xffc00000, u32::MAX - 1] {
        assert!(r.set(key, key));
        assert_eq!(r.get(key), Some(key));
    }
    assert_eq!(r.pages.len(), 1024);
    assert_eq!(r.pages.iter().flatten().count(), 3);
    assert_eq!(r.allocated_pages(), 5);
    assert_eq!(r.get(0x800000), None);
    assert_eq!(r.get(0x401000), None);
    let mut short = RelImage::new(0x400001);
    assert!(short.set(0x400000, 17));
    assert_eq!(short.pages[1].as_ref().unwrap().len(), 1);
    assert!(!short.set(0x400001, 1));
}

#[test]
fn compact_indices_keep_zero_distinct_from_absence_after_promotion() {
    assert_eq!(size_of::<Option<NonZeroU32>>(), 4);
    assert_eq!(size_of::<Option<SpanHandle>>(), 16);
    let mut map = IdImage::new(u32::MAX);
    for i in 0..=16 {
        assert!(map.set(i * 4096, i));
    }
    assert_eq!(map.get(0), Some(0));
    assert_eq!(map.get(1), None);
    assert_eq!(map.get(65536), Some(16));
    assert!(map.set(0, u32::MAX - 1));
    assert!(!map.set(0, u32::MAX));
    assert_eq!(map.get(0), Some(u32::MAX - 1));
    assert!(!map.set(u32::MAX, 0));
}

#[test]
fn sparse_leaves_share_storage_across_directories_without_aliasing() {
    let mut image = RelImage::new(u32::MAX);
    for i in 0..33u32 {
        let k = (i << 22) | (i << 8);
        assert!(image.set(k, i));
        assert!(image.set(k + 255, !i));
        assert!(image.set(k, i + 7));
    }
    assert_eq!(image.storage.len(), 3);
    assert_eq!(image.used, 33);
    for i in 0..33u32 {
        let k = (i << 22) | (i << 8);
        assert_eq!(image.get(k), Some(i + 7));
        assert_eq!(image.get(k + 254), None);
        assert_eq!(image.get(k + 255), Some(!i));
        assert_eq!(image.get(k + 256), None);
    }
}

#[test]
fn a_recycled_window_reuses_storage_without_old_keys() {
    let mut image = RelImage::new_adaptive(u32::MAX);
    for i in 0..64 {
        image.set(i << 18, i);
    }
    let size = image.storage.len();
    image.recycle();
    assert_eq!(image.allocated_pages(), 0);
    for i in (0..64).rev() {
        assert_eq!(image.get(i << 18), None);
        image.set((i << 18) + 1, i);
    }
    assert_eq!(image.storage.len(), size);
    for i in 0..64 {
        assert_eq!(image.get(i << 18), None);
        assert_eq!(image.get((i << 18) + 1), Some(i));
    }
}
