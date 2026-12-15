//! Original mappings for the fully backed pages of a load segment.
use super::{FrameHandle, LogicalRange, MappingView, PAGE};
use std::{cell::Cell, rc::Rc};

/// The allocation, frame handles, and mapping IDs are real. Only their
/// initial page table entries are represented as a contiguous run.
pub(super) struct InitialTail {
    pub(super) lo: u64,
    pub(super) hi: u64,
    pub(super) first: FrameHandle,
    pub(super) mapping: u32,
    pub(super) permissions: u8,
    pub(super) offset: usize,
    pub(super) allocation: usize,
    pub(super) base: Rc<Cell<usize>>,
    pub(super) source_lo: u64,
    pub(super) source_hi: u64,
    pub(super) ranges: Vec<Rc<LogicalRange>>,
    pub(super) retired: RetiredPages,
}

/// Original mappings never return after they are materialized. Leaves record
/// those pages. Each bit in the following level means its entire child word
/// was retired. The storage is allocated only by the first retire operation.
pub(super) struct RetiredPages {
    origin: u64,
    pages: usize,
    words: Box<[u64]>,
}

impl RetiredPages {
    pub(super) fn new(origin: u64, pages: usize) -> Self {
        Self { origin, pages, words: Box::default() }
    }

    pub(super) fn unchanged(&self) -> bool {
        self.words.is_empty()
    }

    #[inline(never)]
    pub(super) fn retire(&mut self, page: u64) {
        let mut bit = (page - self.origin) as usize;
        debug_assert!(bit < self.pages);
        let mut count = self.pages.div_ceil(64);
        if self.words.is_empty() {
            let mut level = count;
            let mut total = level;
            while level > 1 {
                level = level.div_ceil(64);
                total += level;
            }
            self.words = vec![0; total].into_boxed_slice();
        }
        let mut offset = 0;
        loop {
            let word = &mut self.words[offset + (bit >> 6)];
            let mask = 1u64 << (bit & 63);
            if *word & mask != 0 {
                return;
            }
            *word |= mask;
            if *word != u64::MAX || count == 1 {
                return;
            }
            bit >>= 6;
            offset += count;
            count = count.div_ceil(64);
        }
    }

    /// Inspect the two boundary words. Strictly interior words are covered
    /// by the next level; the last partial word is never assumed full.
    #[inline(never)]
    pub(super) fn covers(&self, lo: u64, hi: u64) -> bool {
        debug_assert!(self.origin <= lo && lo < hi && hi - self.origin <= self.pages as u64);
        if self.words.is_empty() {
            return false;
        }
        let mut lo = (lo - self.origin) as usize;
        let mut hi = (hi - self.origin) as usize;
        let mut offset = 0;
        let mut count = self.pages.div_ceil(64);
        loop {
            let a = lo >> 6;
            let b = (hi - 1) >> 6;
            let first = u64::MAX << (lo & 63);
            let last = u64::MAX >> (63 - ((hi - 1) & 63));
            let left = self.words[offset + a];
            if a == b {
                let mask = first & last;
                return left & mask == mask;
            }
            if left & first != first || self.words[offset + b] & last != last {
                return false;
            }
            if a + 1 == b {
                return true;
            }
            lo = a + 1;
            hi = b;
            offset += count;
            count = count.div_ceil(64);
        }
    }

    #[cfg(test)]
    pub(super) fn intervals(&self) -> Vec<(u64, u64)> {
        let mut runs = Vec::new();
        let mut start = None;
        for i in self.origin..self.origin + self.pages as u64 {
            if self.covers(i, i + 1) {
                start.get_or_insert(i);
            } else if let Some(first) = start.take() {
                runs.push((first, i));
            }
        }
        if let Some(first) = start {
            runs.push((first, self.origin + self.pages as u64));
        }
        runs
    }

    #[cfg(test)]
    pub(super) fn word_count(&self) -> usize { self.words.len() }
}

impl InitialTail {
    pub(super) fn active(&self, page: u64) -> bool {
        self.lo <= page && page < self.hi && !self.retired.covers(page, page + 1)
    }

    pub(super) fn view(&self, page: u64) -> MappingView<'_> {
        let delta = (page - self.lo) as u32;
        MappingView {
            frame: FrameHandle {
                slot: self.first.slot + delta,
                generation: self.first.generation,
            },
            permissions: self.permissions,
            id: self.mapping + delta,
            base: &self.base,
            offset: self.offset + delta as usize * PAGE,
            allocation: self.allocation,
            ranges: &self.ranges,
        }
    }
}
