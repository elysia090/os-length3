use super::*;
#[test]
fn adaptive_replaces_then_promotes_on_seventeenth_distinct_key(){
    for stride in [1,4096]{
        let mut r=RelImage::<u64>::new_adaptive(100_000);
        for i in 0..16 {assert!(r.set(i*stride,u64::from(i)));}
        for it in 0..300 {assert!(r.set(3*stride,it));}
        assert_eq!(r.get(3*stride),Some(299));
        assert!(!r.set(100_000,11));assert_eq!(r.get(100_000),None);
        assert_eq!(r.allocated_pages(),0);assert_eq!(r.pages.capacity(),0);assert!(!r.spilled);
        assert!(r.set(16*stride,16));assert!(r.spilled);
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
