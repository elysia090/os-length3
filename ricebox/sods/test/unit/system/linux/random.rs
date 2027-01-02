use super::*;

/// RFC 8439, appendix A.1, test vector 1: a zero key, nonce and counter.
#[test]
fn block_is_chacha20() {
    let block = Random::default().block(0);
    assert_eq!(block[..8], [0x76, 0xb8, 0xe0, 0xad, 0xa0, 0xf1, 0x3d, 0x90]);
    assert_eq!(block[56..], [0xc3, 0x87, 0xb6, 0x69, 0xb2, 0xee, 0x65, 0x86]);
}

#[test]
fn no_output_repeats_and_none_is_the_next_key() {
    let mut random = Random::new(*b"0123456789abcdef");
    let mut long = [0; 200];
    random.fill(&mut long);
    let key: Vec<u8> = random.key.iter().flat_map(|w| w.to_le_bytes()).collect();
    let next = random.image();
    assert_ne!(next, random.image());
    for part in [&key[..8], &next[..8], b"01234567"] {
        assert!(!long.windows(8).any(|w| w == part));
    }
    let mut again = [0; 200];
    Random::new(*b"0123456789abcdef").fill(&mut again);
    assert_eq!(long, again);
}
