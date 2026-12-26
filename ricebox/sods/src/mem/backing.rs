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
    /// Bytes that forks of this memory read too, in place of `bytes`.
    shared: Option<Rc<Vec<u8>>>,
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
            shared: None,
            base,
            live_frames: 0,
            reserved: false,
        }
    }

    /// Another allocation with the same bytes, or an empty one in place of
    /// an allocation that nothing uses.
    pub(super) fn fork(&self) -> Self {
        if self.live_frames == 0 && !self.reserved { return Self::new(0, false); }
        let (length, ready) = (self.len(), self.base.initialized());
        if let Some(shared) = &self.shared {
            let base = Backing { pointer: self.base.pointer.clone(), initial_len: length, ready: Cell::new(ready) };
            return Self {
                bytes: Vec::new(), shared: Some(Rc::clone(shared)), base: Rc::new(base),
                live_frames: self.live_frames, reserved: false,
            };
        }
        // Only what this one has written needs bytes, and copying is all
        // the initialization it needs.
        let mut copy = Self::new(length, true);
        let written = ready.min(length);
        // SAFETY: both runs hold at least `length` bytes, the first
        // `written` of this one are initialized, and they do not overlap.
        unsafe { self.base.pointer.get().copy_to_nonoverlapping(copy.base.pointer.get(), written) };
        copy.base.ready.set(ready);
        if ready == usize::MAX {
            // SAFETY: the copy filled all `length` bytes.
            unsafe { copy.bytes.set_len(length) };
        }
        (copy.live_frames, copy.reserved) = (self.live_frames, self.reserved);
        copy
    }

    /// Let forks read these bytes. Nothing writes them before `own`.
    pub(super) fn share(&mut self) {
        assert!(!self.reserved && self.shared.is_none());
        let length = self.len();
        self.write(length);
        self.base.ready.set(usize::MAX);
        self.shared = Some(Rc::new(std::mem::take(&mut self.bytes)));
    }

    /// Stop sharing, with a copy if another memory still reads the bytes.
    pub(super) fn own(&mut self) {
        let Some(shared) = self.shared.take() else { return };
        self.bytes = Rc::try_unwrap(shared).unwrap_or_else(|shared| shared.to_vec());
        self.base.pointer.set(self.bytes.as_mut_ptr());
    }

    pub(super) fn len(&self) -> usize {
        self.shared.as_ref().map_or(self.bytes.len(), |s| s.len()).max(self.base.initial_len)
    }

    pub(super) fn read(&self, end: usize) -> &[u8] {
        if let Some(shared) = &self.shared { return &shared[..end]; }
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
        self.own();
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
        if self.shared.take().is_some() {
            self.bytes = vec![0; previous];
            self.base.pointer.set(self.bytes.as_mut_ptr());
        }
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
