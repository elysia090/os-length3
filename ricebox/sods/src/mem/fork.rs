//! The memories of several processes in one engine. A child starts as a
//! copy of its parent with the same frame and mapping numbers, so that
//! translations of the program's text hold in both. The engine executes
//! the memory it owns; the others wait outside until they are exchanged.
use super::{*, backing::Allocation};
use crate::system::linux::elf::{Image, Run};
use std::collections::HashMap;

impl Memory {
    /// Copy all mapped memory. Nothing written later is shared.
    pub(crate) fn fork(&self) -> Self {
        debug_assert!(self.local_read_scope());
        let allocations: Vec<_> = self.allocations.iter().map(Allocation::fork).collect();
        let mut ranges = HashMap::new();
        let maps = self.maps.borrow().fork(&allocations, &mut |range| {
            Rc::clone(ranges.entry(range.id).or_insert_with(|| Rc::new(LogicalRange {
                id: range.id, start: range.start, end: range.end.clone(),
            })))
        });
        Self {
            frames: self.frames.clone(),
            allocations,
            // An unused allocation left no bytes behind to use again.
            free_allocations: BTreeMap::new(),
            next_range: self.next_range,
            free: self.free.clone(),
            maps: Rc::new(RefCell::new(maps)),
            next_mapping: self.next_mapping,
            retext: self.retext,
            program: self.program.clone(),
            altered: self.altered,
            ..Self::default()
        }
    }

    /// The same reservation in a fork of its memory.
    pub(crate) fn fork_region(&self, region: &AnonymousRegion) -> AnonymousRegion {
        let maps = self.maps.borrow();
        let range = maps.view(region.range.start >> 12).and_then(|m| {
            m.ranges.iter().find(|r| r.id == region.range.id).map(Rc::clone)
        });
        // An empty reservation has no page left that names it.
        let range = range.unwrap_or_else(|| Rc::new(LogicalRange {
            id: region.range.id, start: region.range.start, end: region.range.end.clone(),
        }));
        AnonymousRegion { range, allocation: region.allocation, length: region.length }
    }

    /// Let another process's memory take this one's place. Compiled code
    /// reaches memory only through what stays here: the shared map cell and
    /// the grants, which start again empty.
    pub(crate) fn exchange(&mut self, other: &mut Self) {
        debug_assert!(self.local_read_scope() && other.local_read_scope());
        std::mem::swap(&mut self.frames, &mut other.frames);
        std::mem::swap(&mut self.allocations, &mut other.allocations);
        std::mem::swap(&mut self.free_allocations, &mut other.free_allocations);
        std::mem::swap(&mut self.next_range, &mut other.next_range);
        std::mem::swap(&mut self.free, &mut other.free);
        std::mem::swap(&mut self.next_mapping, &mut other.next_mapping);
        std::mem::swap(&mut self.retext, &mut other.retext);
        std::mem::swap(&mut self.program, &mut other.program);
        std::mem::swap(&mut self.altered, &mut other.altered);
        self.maps.swap(&other.maps);
        self.translations = Default::default();
        self.grants.get_mut().revoke();
        self.lookups.set(None);
        self.fetched_page = None;
    }

    /// Has any executable page changed since the last call? Then the
    /// memories of a family no longer agree on the program's text.
    pub(crate) fn take_retext(&mut self) -> bool { std::mem::take(&mut self.retext) }

    /// Is some page both writable and executable?
    pub(crate) fn writable_text(&self) -> bool { self.maps.borrow().writable_text() }

    /// The loader has mapped the program as its file describes it. The
    /// pages in `program` stay so unless `altered`.
    pub(crate) fn loaded(&mut self, program: &[(u64, u64)]) {
        (self.retext, self.altered, self.program) = (false, false, program.into());
    }
    pub(crate) fn altered(&self) -> bool { self.altered }

    /// Remove every page outside the given runs, which are in order.
    pub(crate) fn keep(&mut self, runs: &[(u64, u64)], index: &mut SpanIndex) {
        let mut from = 0;
        for &(lo, hi) in runs.iter().chain(&[(u64::MAX >> 12 << 12, 0)]) {
            self.unmap_range(from, lo, index);
            from = hi;
        }
    }

    /// Note a change of rights on pages `lo..hi` before it happens.
    pub(super) fn note_rights(&mut self, lo: u64, hi: u64, permissions: u8) {
        let maps = self.maps.borrow();
        self.retext |= permissions & EXECUTE != 0 || maps.grants(lo, hi, EXECUTE, 0);
        self.altered |= self.program.iter().any(|&(start, end)| start < hi << 12 && lo << 12 < end);
    }

    /// The program's pages were mapped again as they were.
    pub(crate) fn reloaded(&mut self) { self.altered = false; }

    /// Map a run of a program's segments with the bytes of its file.
    pub(crate) fn load(&mut self, image: &Image, run: Run<'_>, index: &mut SpanIndex) -> Result<usize, &'static str> {
        let (lo, hi) = run.pages();
        let frames = self.new_load_run(((hi - lo) >> 12) as usize, false);
        let range = self.logical_range(lo, hi);
        self.install_load_extent(lo >> 12, &frames, run.permissions(), &[range], index, false)?;
        for segment in run.segments {
            self.initialize_payload(frames[0], (segment.address - lo) as usize, image.content(segment)).map_err(|()| "load capacity")?;
        }
        Ok(self.frames[frames[0].slot as usize].allocation)
    }

    /// The same for pages that forks of this memory need not copy.
    pub(crate) fn load_shared(&mut self, image: &Image, run: Run<'_>, index: &mut SpanIndex) -> Result<(), &'static str> {
        let allocation = self.load(image, run, index)?;
        self.allocations[allocation].share();
        Ok(())
    }

    /// Pages that may be written need storage that no other memory reads.
    pub(super) fn own_pages(&mut self, lo: u64, hi: u64) {
        let maps = self.maps.borrow();
        for page in lo..hi {
            let Some(allocation) = maps.view(page).map(|m| self.frames[m.frame.slot as usize].allocation) else { continue };
            self.allocations[allocation].own();
        }
    }
}

#[cfg(test)]
#[path = "../../test/unit/mem/fork.rs"]
mod tests;
