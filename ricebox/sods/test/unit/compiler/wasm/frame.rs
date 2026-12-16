use super::frame::{ENTER, LEAVE};

#[test]
fn frame_code_matches_the_region_abi() {
    // Pin the wire encoding independently of emitter constants and Rust layout.
    let mut head = vec![
        0x20, 0, 0x28, 2, 0, 0x21, 28, 0x20, 0, 0x28, 2, 4, 0x21, 29, 0x20, 0, 0x41, 8, 0x6a, 0x21,
        30,
    ];
    let mut tail = Vec::new();
    for i in 0..16u8 {
        head.extend([0x20, 28, 0x29, 3, i * 8, 0x21, 2 + i]);
        tail.extend([0x20, 28, 0x20, 2 + i, 0x37, 3, i * 8]);
    }
    head.extend([
        0x20, 28, 0x29, 3, 0x88, 1, 0x21, 18, 0x20, 28, 0x29, 3, 0x80, 1, 0x21, 24, 0x20, 24, 0x21,
        25, 0x20, 1, 0x21, 19,
    ]);
    tail.extend([
        0x20, 28, 0x20, 18, 0x37, 3, 0x88, 1, 0x20, 28, 0x20, 25, 0x37, 3, 0x80, 1, 0x20, 0, 0x20,
        31, 0x37, 3, 16, 0x20, 1, 0x20, 19, 0x6b, 0x0b,
    ]);
    assert_eq!(&ENTER[..], head.as_slice());
    assert_eq!(&LEAVE[..], tail.as_slice());
}
