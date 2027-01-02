//! A byte pipe between processes of one run. An end counts as open while
//! any open file description holds it, in whichever process.
use std::{cell::{Cell, RefCell}, collections::VecDeque, rc::Rc};

pub(crate) const CAPACITY: usize = 65536;
/// A write of at most this many bytes is never split.
pub(crate) const ATOMIC: usize = 4096;

struct Pipe {
    bytes: RefCell<VecDeque<u8>>,
    /// Open read ends and open write ends.
    open: [Cell<u32>; 2],
    inode: u64,
}

pub(crate) struct End {
    pipe: Rc<Pipe>,
    writes: bool,
}

impl End {
    /// The read end and the write end of a new pipe.
    pub(crate) fn pair(inode: u64) -> [Self; 2] {
        let pipe = Rc::new(Pipe { bytes: RefCell::default(), open: [Cell::new(1), Cell::new(1)], inode });
        [Self { pipe: Rc::clone(&pipe), writes: false }, Self { pipe, writes: true }]
    }
    pub(crate) fn writes(&self) -> bool { self.writes }
    pub(crate) fn inode(&self) -> u64 { self.pipe.inode }
    /// Does anyone still hold the other end?
    pub(crate) fn connected(&self) -> bool { self.pipe.open[usize::from(!self.writes)].get() != 0 }
    pub(crate) fn queued(&self) -> usize { self.pipe.bytes.borrow().len() }
    pub(crate) fn room(&self) -> usize { CAPACITY - self.queued() }
    /// The first bytes, which stay until `consume` takes them.
    pub(crate) fn peek(&self, count: usize) -> Vec<u8> {
        self.pipe.bytes.borrow().iter().take(count).copied().collect()
    }
    pub(crate) fn consume(&self, count: usize) { self.pipe.bytes.borrow_mut().drain(..count); }
    pub(crate) fn append(&self, bytes: &[u8]) {
        debug_assert!(bytes.len() <= self.room());
        self.pipe.bytes.borrow_mut().extend(bytes);
    }
}

impl Drop for End {
    fn drop(&mut self) {
        let open = &self.pipe.open[usize::from(self.writes)];
        open.set(open.get() - 1);
    }
}
