use super::*;
fn raised(start: u64) -> (SpanIndex, SpanHandle) {
    let mut v = SpanIndex::new(4);
    let h = v.insert(0, 4, &[ByteSource{frame:7,offset:4,mapping:1}]).unwrap();
    v.write_generation=start;
    (v,h)
}
#[test]
fn other_frames_remain_watched_across_batched_bytes_and_wrap() {
    for epoch in [0, 15, u64::MAX-4096, u64::MAX-4, u64::MAX] {
        for n in [0u16, 1, 2, 16, 4080, 4096] {
            let (mut a,ha)=raised(epoch);let (mut b,hb)=raised(epoch);
            for i in 0..n {a.write(8,i,1);}
            assert!(b.advance_if_unwatched_frame(8,n));
            assert_eq!(a.write_generation,b.write_generation);
            assert_eq!(a.work(),b.work());
            assert!(!b.advance_if_unwatched_frame(7,n));
            a.write(7,4,1);b.write(7,4,1);
            assert_eq!(a.get(ha),b.get(hb));assert_eq!(a.work(),b.work());
        }
    }
}
