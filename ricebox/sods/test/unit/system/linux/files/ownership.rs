use super::*;
#[test]
fn unbound_input_refuses_but_a_declared_file_can_replace_its_slot() {
    let mut fs = FileSystem::default();
    let alias = fs.duplicate(0, 7, false).unwrap() as u64;
    for count in [0, 1, 16] {
        assert_eq!(fs.read(0, count), Err(UNAVAILABLE));
        assert_eq!(fs.read(alias, count), Err(UNAVAILABLE));
    }
    fs.add(b"/data", 0o100644, b"abc".to_vec()).unwrap();
    let input = fs.open(b"/data", 0).unwrap() as u64;
    assert_eq!(fs.duplicate_to(input, 0, false), Ok(0));
    assert_eq!(fs.read(0, 0), Ok(Vec::new()));
    assert_eq!(fs.read(0, 2), Ok(b"ab".to_vec()));
    fs.advance(0, 2);
    assert_eq!(fs.read(input, 9), Ok(b"c".to_vec()));
    fs.advance(input, 1);
    assert_eq!(fs.read(0, 1), Ok(Vec::new()));
    assert_eq!(fs.read(alias, 0), Err(UNAVAILABLE));
    assert_eq!(fs.close(alias), 0);
    assert_eq!(fs.read(alias, 0), Err(-9));
}
#[test]
fn duplicate_shares_offset_not_descriptor_flags_or_path_replacement() {
    let mut fs = FileSystem::default();
    fs.add(b"/data", 0o100644, b"abcdef".to_vec()).unwrap();
    let a = fs.open(b"/data", 0x80000).unwrap() as u64;
    let b = fs.duplicate(a, 0, false).unwrap() as u64;
    assert_eq!(fs.descriptor_flags(a), Ok(1));
    assert_eq!(fs.descriptor_flags(b), Ok(0));
    assert_eq!(fs.read(a, 2).unwrap(), b"ab");
    fs.advance(a, 2);
    assert_eq!(fs.read(b, 2).unwrap(), b"cd");
    fs.add(b"/data", 0o100644, b"new".to_vec()).unwrap();
    assert_eq!(fs.read(b, 4).unwrap(), b"cdef");
    assert_eq!(fs.seek(b, 100, 0), Ok(100));
    assert_eq!(fs.read(a, 8).unwrap(), b"");
    assert_eq!(fs.close(a), 0);
    assert_eq!(fs.close(b), 0);
    assert_eq!(fs.close(0), 0);
    assert_eq!(fs.open(b"/data", 0), Ok(0));
}
