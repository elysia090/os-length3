//! Original mappings for a fully backed, zero-filled tail of a load segment.
use super::{FrameHandle, LogicalRange, MappingView, PAGE};
use std::{cell::Cell, collections::BTreeMap, rc::Rc};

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
    pub(super) retired: RetiredRuns,
}

/// Maximal disjoint half-open intervals of pages removed from the original
/// run. A replacement explicit mapping may exist for a retired page.
#[derive(Default)]
pub(super) struct RetiredRuns(BTreeMap<u64, u64>);

impl RetiredRuns {
    pub(super) fn covers(&self, lo: u64, hi: u64) -> bool {
        debug_assert!(lo < hi);
        self.0
            .range(..=lo)
            .next_back()
            .is_some_and(|(_, &end)| hi <= end)
    }

    pub(super) fn retire(&mut self, page: u64) {
        let left = self.0.range(..=page).next_back().map(|(&lo, &hi)| (lo, hi));
        if left.is_some_and(|(_, hi)| page < hi) {
            return;
        }
        // Page numbers are guest addresses shifted right by 12; page + 1 fits.
        let hi = self.0.remove(&(page + 1)).unwrap_or(page + 1);
        if let Some((lo, end)) = left
            && end == page
        {
            *self.0.get_mut(&lo).unwrap() = hi;
        } else {
            self.0.insert(page, hi);
        }
    }

    #[cfg(test)]
    pub(super) fn intervals(&self) -> impl Iterator<Item = (&u64, &u64)> { self.0.iter() }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }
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
