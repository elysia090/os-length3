use super::*;
use crate::mem::index::ByteSource;
use crate::system::linux::files::{InputEntry, UNAVAILABLE};
use crate::mem::{ExternalMemory, Fault};
use std::{cell::{Cell, RefCell}, rc::Rc};

pub(super) const NAME: u64 = 0x1000;
pub(super) const OUT: u64 = NAME + 2048;

// Ordinary, owned inputs only. Count reads of a valid page so precedence
// tests can distinguish "returned EINVAL" from "read the name, then EINVAL".
pub(super) struct Page {
    pub(super) bytes: RefCell<[u8; 4096]>,
    reads: Cell<usize>,
}
struct MappedPage(Rc<Page>);
impl ExternalMemory for MappedPage {
    fn fetch(&self, _: u64) -> Result<(u8, ByteSource), Fault> {
        panic!("a pathname syscall must not fetch an instruction")
    }
    fn read(&self, address: u64, dst: &mut [u8]) -> Result<(), Fault> {
        let off = usize::try_from(address - NAME).unwrap();
        let len = dst.len();
        dst.copy_from_slice(&self.0.bytes.borrow()[off..off + len]);
        self.0.reads.set(self.0.reads.get() + dst.len());
        Ok(())
    }
    fn write(&self, address: u64, src: &[u8]) -> Result<(), Fault> {
        let off = usize::try_from(address - NAME).unwrap();
        self.0.bytes.borrow_mut()[off..off + src.len()].copy_from_slice(src);
        Ok(())
    }
    fn permits(&self, address: u64, len: usize, _: u8) -> bool {
        address >= NAME && address.checked_add(len as u64).is_some_and(|e| e <= NAME + 4096)
    }
    fn epoch(&self) -> u64 { 0 }
    fn authorized(&self, _: u64, _: ByteSource) -> bool { false }
}
pub(super) struct NoDevice;
impl Io for NoDevice {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 {
        panic!("a pathname syscall must not write to a device")
    }
}

fn entry(path: &[u8], mode: u32, complete: bool) -> InputEntry {
    let file = mode & 0o170000 == 0o100000;
    InputEntry {
        path: path.to_vec(), mode, uid: 65534, gid: 65534,
        size: if file { 3 } else { 0 }, bytes: file.then(|| b"cat".to_vec()), complete,
    }
}

pub(super) struct Fixture {
    pub(super) process: LinuxProcessState,
    pub(super) memory: Memory,
    pub(super) page: Rc<Page>,
    pub(super) index: SpanIndex,
}
impl Fixture {
    pub(super) fn new() -> Self {
        let mut entries = Vec::new();
        let mut prefix = Vec::new();
        for &component in b"abcdefg" {
            prefix.extend_from_slice(&[b'/', component]);
            entries.push(entry(&prefix, 0o40755, true));
        }
        prefix.extend_from_slice(b"/z");
        entries.push(entry(&prefix, 0o100644, false));
        for (path, mode, complete) in [
            (b"/f".as_slice(), 0o100644, false),
            (b"/locked".as_slice(), 0o40644, true),
            (b"/partial".as_slice(), 0o40755, false),
        ] {
            entries.push(entry(path, mode, complete));
        }
        let mut process = LinuxProcessState::new(0x80000);
        process.namespace(entries).unwrap();
        let page = Rc::new(Page { bytes: RefCell::new([0; 4096]), reads: Cell::new(0) });
        Self { process, memory: Memory::external(Box::new(MappedPage(Rc::clone(&page)))),
            page, index: SpanIndex::new(64) }
    }
    pub(super) fn call(&mut self, op: u64, fd: i32, name: &[u8], flags: u32) -> i64 {
        assert!(name.len() < 2048);
        {
            let mut page = self.page.bytes.borrow_mut();
            page[..name.len()].copy_from_slice(name);
            page[name.len()] = 0;
        }
        self.page.reads.set(0);
        let mut cpu = Cpu::default();
        cpu.registers[0] = op;
        let (di, si, dx, r10) = match op {
            2 => (NAME, u64::from(flags), 0, 0),
            257 => (fd as i64 as u64, NAME, u64::from(flags), 0),
            262 => (fd as i64 as u64, NAME, OUT, u64::from(flags)),
            _ => unreachable!(),
        };
        cpu.registers[7] = di;
        cpu.registers[6] = si;
        cpu.registers[2] = dx;
        cpu.registers[10] = r10;
        match self.process.syscall(&mut cpu, &mut self.memory, &mut self.index, &mut NoDevice) {
            SyscallOutcome::Value(value) => { assert_ne!(value, UNAVAILABLE); value }
            SyscallOutcome::Unsupported => UNAVAILABLE,
            other => panic!("unexpected syscall result: {other:?}"),
        }
    }
}

#[test]
fn deep_absolute_stat_and_open_still_select_the_declared_file() {
    let mut f = Fixture::new();
    let name = b"/a/b/c/d/e/f/g/z";
    assert_eq!(f.call(262, 63, name, 0), 0); // absolute paths ignore the dirfd
    assert_eq!(f.page.reads.get(), name.len() + 1);
    let stat = f.page.bytes.borrow()[2048..2048 + 144].to_vec();
    assert_eq!(u32::from_le_bytes(stat[24..28].try_into().unwrap()), 0o100644);
    assert_eq!(u64::from_le_bytes(stat[48..56].try_into().unwrap()), 3);
    assert_eq!(f.call(257, 63, name, 0), 3);
    assert_eq!(f.process.files.read(3, 3).unwrap(), b"cat");
    assert_eq!(f.call(262, 3, b"", 0x1000), 0);
    assert_eq!(&f.page.bytes.borrow()[2048..2048 + 144], stat.as_slice());
    assert_eq!(f.call(2, -100, name, 0), 4);
}

#[test]
fn descriptor_and_flag_checks_keep_their_syscall_specific_position() {
    let mut f = Fixture::new();
    let bad = 0x4000;
    assert_eq!(f.call(262, -100, b"/locked/file", bad), -22);
    assert_eq!(f.page.reads.get(), 0);
    assert_eq!(f.call(257, -100, b"/locked/file", bad), -13);
    assert_eq!(f.call(257, -100, b"/f", bad), -22);
    assert_eq!(f.call(257, -100, b"/f/", bad), -20);
    assert_eq!(f.call(257, -100, b"/a/missing/", bad), -22);
    assert_eq!(f.call(257, -100, b"/a/missing/leaf", bad), -2);
    assert_eq!(f.call(257, -100, b"/partial/missing/leaf", bad), UNAVAILABLE);
    assert_eq!(f.call(262, -100, b"/a/missing", 0), -2);
    assert_eq!(f.call(262, -100, b"/partial/missing", 0), UNAVAILABLE);
    assert_eq!(f.call(262, -100, b"//a/./b/../b", 0), 0);
    assert_eq!(f.call(262, -100, b"/f/..", 0), -20);
    assert_eq!(f.call(262, -100, b"", 0), -2);
    assert_eq!(f.call(262, -100, b"", 0x1000), 0);

    assert_eq!(f.call(257, -100, b"/a/b", 0), 3);
    assert_eq!(f.call(262, 3, b"c", 0), 0);
    // The fd's directory remains usable, but a rooted pass sees its ancestor.
    // The check happens after open flags, just as in the original *at calls.
    f.process.grant(b"/a", 0o40644, Vec::new()).unwrap();
    assert_eq!(f.call(262, 3, b"c", 0), -13);
    assert_eq!(f.call(257, 3, b"c", bad), -22);
    for fd in 4..64 {
        assert_eq!(f.call(257, -100, b"/f", 0), fd);
    }
    assert_eq!(f.call(257, -100, b"/f/", bad), -24);
    assert_eq!(f.page.reads.get(), 0);
}

#[test]
fn rooted_path_is_walked_once_but_a_directory_fd_keeps_its_ancestor_check() {
    use crate::system::linux::files::name_lookup_work::during;

    let mut f = Fixture::new();
    let file = b"/a/b/c/d/e/f/g/z";
    let parent = b"/a/b/c/d/e/f/g";
    // Absolute: eight searchable parents, then one final node.
    let stat = during(|| f.call(262, -100, file, 0));
    let open = during(|| f.call(257, -100, file, 0));

    // The fd checks its own directory for "z", but not its seven ancestors.
    // The rooted recheck of the full eight-component name remains necessary.
    let dirfd = f.call(257, -100, parent, 0);
    assert_eq!(dirfd, 4);
    let relative_stat = during(|| f.call(262, dirfd as i32, b"z", 0));
    let relative_open = during(|| f.call(257, dirfd as i32, b"z", 0));
    assert_eq!([stat, open, relative_stat, relative_open], [(0, 9), (3, 9), (0, 10), (5, 10)]);
}
