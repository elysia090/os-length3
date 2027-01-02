use super::*;
#[test]
fn headless_terminal_open_returns_enxio_without_a_descriptor() {
    let mut fs = FileSystem::from_entries(Vec::new()).unwrap();
    let before = fs.free_descriptors;
    for flags in [0, 1, 2, 0x8802] {
        assert_eq!(fs.open(b"/dev/tty", flags), Err(-6));
        assert_eq!(fs.free_descriptors, before);
    }
    assert_eq!(fs.open(b"/dev/tty", 0x10000), Err(-20));
    assert_eq!(fs.free_descriptors, before);
    assert_eq!(fs.stat(b"/dev/tty").unwrap().device, 0x500);
    assert_eq!(fs.open(b"/dev/absent", 0), Err(UNAVAILABLE));
}
#[test]
fn descriptor_and_status_flags_are_distinct() {
    let mut fs = FileSystem::default();
    fs.add(b"/data", 0o100644, b"data".to_vec()).unwrap();
    let fd = fs.open(b"/data", 0x80000 | 0x800).unwrap() as u64;
    assert_eq!(fs.descriptor_flags(fd), Ok(1));
    assert_eq!(fs.flags(fd), Ok(0x8800));
    assert_eq!(fs.close(fd), 0);
    assert_eq!(fs.descriptor_flags(fd), Err(-9));
    assert_eq!(fs.flags(fd), Err(-9));
    assert_eq!(fs.open(b"/data", 0x4000), Err(-22));
}
