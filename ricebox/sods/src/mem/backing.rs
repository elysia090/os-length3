//! A frame run holds a single contiguous allocation. A freshly reserved ELF
//! run may have an implicit zero suffix. Once materialized, a byte never
//! returns to that suffix, even across aliases or raw address exposures.
use std::{cell::Cell, rc::Rc};

pub(super) struct Backing {
    pointer: Cell<*mut u8>,
    initial_len: usize,
    // usize::MAX denotes ordinary fully initialized storage, including a
    // run that can later grow. Only fixed, fresh ELF runs defer a suffix.
    ready: Cell<usize>,
}

impl Backing {
    pub(super) fn address(&self) -> usize {
        self.pointer.get() as usize
    }

    pub(super) fn initialized(&self) -> usize {
        self.ready.get()
    }

    pub(super) fn materialize(&self, end: usize) {
        let old = self.ready.get();
        if end <= old {
            return;
        }
        assert!(end <= self.initial_len && !self.pointer.get().is_null());
        // SAFETY: the owner reserves the entire run before installing any
        // mapping, and never reallocates while a suffix is implicit. Every
        // previously borrowed or exposed slice ends at or before old. This
        // non-reentrant fill touches only disjoint, still spare capacity.
        unsafe { self.pointer.get().add(old).write_bytes(0, end - old) };
        self.ready.set(end);
    }
}

pub(super) struct Allocation {
    bytes: Vec<u8>,
    pub(super) base: Rc<Backing>,
    pub(super) live_frames: usize,
    pub(super) reserved: bool,
}

impl Allocation {
    pub(super) fn new(length: usize, deferred: bool) -> Self {
        let mut bytes = if deferred {
            Vec::with_capacity(length)
        } else {
            vec![0; length]
        };
        let base = Rc::new(Backing {
            pointer: Cell::new(bytes.as_mut_ptr()),
            initial_len: length,
            ready: Cell::new(if deferred { 0 } else { usize::MAX }),
        });
        Self {
            bytes,
            base,
            live_frames: 0,
            reserved: false,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.bytes.len().max(self.base.initial_len)
    }

    pub(super) fn read(&self, end: usize) -> &[u8] {
        if end <= self.bytes.len() {
            return &self.bytes[..end];
        }
        assert!(end <= self.base.initial_len);
        self.base.materialize(end);
        // SAFETY: materialize initialized these bytes in the reserved run.
        // No future extension overlaps this shared prefix.
        unsafe { std::slice::from_raw_parts(self.bytes.as_ptr(), end) }
    }

    pub(super) fn write(&mut self, end: usize) -> &mut [u8] {
        if end > self.bytes.len() {
            assert!(end <= self.base.initial_len);
            self.base.materialize(end);
            // SAFETY: ownership is exclusive and the complete prefix was
            // initialized by materialize, including any earlier raw stores.
            unsafe { self.bytes.set_len(end) };
        }
        &mut self.bytes[..end]
    }

    /// Last-frame release revokes all guest aliases. A recycled run has
    /// ordinary, fully initialized storage before any new mapping is visible.
    pub(super) fn reuse(&mut self, length: usize) {
        let previous = self.len();
        if self.base.initialized() != usize::MAX {
            self.bytes.clear();
            self.base.ready.set(usize::MAX);
            self.grow(previous.max(length));
        } else {
            if length > previous {
                self.grow(length);
            }
            self.bytes[..length.min(previous)].fill(0);
        }
    }

    pub(super) fn grow(&mut self, end: usize) {
        assert!(self.base.ready.get() == usize::MAX && end >= self.len());
        self.base.pointer.set(std::ptr::null_mut());
        self.bytes.resize(end, 0);
        self.base.pointer.set(self.bytes.as_mut_ptr());
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        self.base.pointer.set(std::ptr::null_mut());
    }
}
