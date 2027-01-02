//! Each guest page has one mapping: an explicit row or an unmodified page
//! of an initial contiguous run. AddressView consults this same table.
use super::{FrameHandle, Mapping, MappingView, initial_extent::InitialExtent};
use std::collections::BTreeMap;
use {super::LogicalRange, std::rc::Rc};

const SMALL_PAGES: usize = 8;

#[derive(Default)]
pub(super) struct PageTable {
    pub(super) len: usize,
    pub(super) keys: [u64; SMALL_PAGES],
    vals: [Option<Mapping>; SMALL_PAGES],
    pub(super) tree: BTreeMap<u64, Mapping>,
    // Key both directories by the exclusive end. Occupancy merges
    // adjacent pages regardless of ownership and grants no permissions.
    initial: BTreeMap<u64, InitialExtent>,
    occupied: Runs,
    // Permissions can span unrelated mappings or split a single backing.
    // Store only their boundaries. The three sets are the authority for
    // both explicit rows and initial extents.
    rights: [Runs; 3],
}

#[inline(never)]
fn small_page_position(keys: &[u64], page: u64) -> Option<usize> {
    keys.iter().position(|&key| key == page)
}

/// Maximal disjoint [start, end) intervals keyed by end. A single edit
/// creates at most two boundaries. Interior boundaries are consumed once.
#[derive(Default, Clone)]
struct Runs(BTreeMap<u64, u64>);

impl Runs {
    fn next(&self, page: u64) -> Option<(u64, u64)> {
        self.0.range(page + 1..).next().map(|(&end, &start)| (start, end))
    }

    fn through(&self, page: u64) -> u64 {
        self.next(page).filter(|&(start, _)| start <= page).map_or(page, |(_, end)| end)
    }

    fn set(&mut self, mut lo: u64, mut hi: u64, grant: bool) {
        debug_assert!(lo < hi);
        // A grant joins touching neighbors. A removal touches only overlaps.
        let key = lo + u64::from(!grant);
        while let Some((&end, &start)) = self.0.range(key..).next() {
            if start > hi || !grant && start == hi { break; }
            if grant && start <= lo && hi <= end { return; }
            self.0.remove(&end);
            if grant {
                lo = lo.min(start);
                hi = hi.max(end);
            } else {
                if start < lo { self.0.insert(lo, start); }
                if end > hi {
                    self.0.insert(end, hi);
                    return;
                }
            }
        }
        if grant { self.0.insert(hi, lo); }
    }
}

impl PageTable {
    /// The same table over copies of all allocations.
    pub(super) fn fork(
        &self, allocations: &[super::backing::Allocation],
        range: &mut dyn FnMut(&LogicalRange) -> Rc<LogicalRange>,
    ) -> Self {
        let mut copy = |m: &Mapping| Mapping {
            base: Rc::clone(&allocations[m.allocation].base),
            ranges: m.ranges.iter().map(|r| range(r)).collect(),
            ..*m
        };
        let vals = std::array::from_fn(|i| self.vals[i].as_ref().map(&mut copy));
        let tree = self.tree.iter().map(|(&page, m)| (page, copy(m))).collect();
        let initial = self.initial.iter().map(|(&end, e)| (end, InitialExtent {
            base: Rc::clone(&allocations[e.allocation].base),
            ranges: e.ranges.iter().map(|r| range(r)).collect(),
            retired: e.retired.clone(),
            ..*e
        })).collect();
        Self { len: self.len, keys: self.keys, vals, tree, initial, occupied: self.occupied.clone(), rights: self.rights.clone() }
    }

    pub(super) fn writable_text(&self) -> bool {
        self.rights[2].0.iter().any(|(&hi, &lo)| self.rights[1].next(lo).is_some_and(|(start, _)| start < hi))
    }

    /// Does any page in `lo..hi` grant `with` but not `without`?
    pub(super) fn grants(&self, lo: u64, hi: u64, with: u8, without: u8) -> bool {
        let [with, without] = [with, without].map(|mask| self.rights.get(mask.trailing_zeros() as usize));
        let mut at = lo;
        while let Some((start, end)) = with.unwrap().next(at).filter(|&(start, _)| start < hi) {
            let start = start.max(lo);
            if without.is_none_or(|r| r.through(start) < end.min(hi)) { return true; }
            at = end;
        }
        false
    }

    pub(super) fn set_rights(&mut self, lo: u64, hi: u64, mask: u8) {
        for (i, runs) in self.rights.iter_mut().enumerate() {
            runs.set(lo, hi, mask & (1 << i) != 0);
        }
    }

    /// First inaccessible page for precisely the requested combination.
    /// A zero access mask still requires presence.
    pub(super) fn permitted_end(&self, page: u64, access: u8) -> u64 {
        if access & !7 != 0 { return page; }
        if access == 0 { return self.occupied.through(page); }
        self.rights.iter().enumerate().filter(|(i, _)| access & (1 << i) != 0)
            .map(|(_, r)| r.through(page)).min().unwrap()
    }

    fn permissions(&self, page: u64, mut end: u64, access: u8) -> (u8, u64) {
        let mut mask = 0;
        for (i, runs) in self.rights.iter().enumerate() {
            if let Some((lo, hi)) = runs.next(page) {
                if lo <= page {
                    mask |= 1 << i;
                    if access & (1 << i) != 0 { end = end.min(hi); }
                }
            }
        }
        (mask, end)
    }

    pub(super) fn can_install(&self, lo: u64, hi: u64) -> bool {
        !self.overlaps(lo, hi) && self.initial.range(lo + 1..).next().is_none_or(|(_, r)| r.lo >= hi)
    }

    pub(super) fn install_initial_extent(&mut self, extent: InitialExtent, permissions: u8) {
        debug_assert!(self.can_install(extent.lo, extent.hi));
        self.occupied.set(extent.lo, extent.hi, true);
        self.set_rights(extent.lo, extent.hi, permissions);
        self.initial.insert(extent.hi, extent);
    }

    #[inline]
    fn extent_at(&self, page: u64) -> Option<&InitialExtent> {
        let (_, extent) = self.initial.range(page + 1..).next()?;
        (extent.lo <= page).then_some(extent)
    }

    fn extent_mut(&mut self, page: u64) -> Option<&mut InitialExtent> {
        let (_, extent) = self.initial.range_mut(page + 1..).next()?;
        (extent.lo <= page).then_some(extent)
    }

    #[inline(always)]
    pub(super) fn view(&self, page: u64) -> Option<MappingView<'_>> {
        let (mask, _) = self.permissions(page, page + 1, 0);
        if let Some(r) = self.extent_at(page) && r.active(page) {
            return Some(r.view(page, mask));
        }
        Some(self.explicit(&page)?.view(mask))
    }

    // A retired original page is either a hole or an explicit row.
    // The mapping IDs and frames remain affine across permission changes.
    fn backing(&self, page: u64) -> Option<(&InitialExtent, u64)> {
        let r = self.extent_at(page)?;
        if !r.active(page) { return None; }
        let mut end = r.hi;
        if !r.retired.unchanged() {
            end = end.min(self.occupied.through(page));
            let keys = &self.keys[..self.len];
            if let Some(&p) = keys.get(keys.partition_point(|&p| p < page)) { end = end.min(p); }
            if let Some((&p, _)) = self.tree.range(page..end).next() { end = p; }
        }
        debug_assert!(page < end);
        Some((r, end))
    }

    // The view describes the first page. On success, the requested
    // bits and backing stay valid through end, regardless of other bits.
    pub(super) fn run(&self, page: u64, access: u8) -> Option<(MappingView<'_>, u64)> {
        if let Some((r, end)) = self.backing(page) {
            let (mask, end) = self.permissions(page, end, access);
            return Some((r.view(page, mask), end));
        }
        Some((self.explicit(&page)?.view(self.permissions(page, page + 1, 0).0), page + 1))
    }

    pub(super) fn mapping_run(&self, page: u64) -> (u32, u64) {
        if let Some((r, end)) = self.backing(page) {
            return (r.mapping + (page - r.lo) as u32, end);
        }
        (self.explicit(&page).expect("covered page").id, page + 1)
    }

    pub(super) fn original_read_extent(&self, address: u64, limit: usize) -> Option<(usize, usize, usize)> {
        let (m, end) = self.run(address >> 12, super::READ)?;
        if m.permissions & super::READ == 0 { return None; }
        let length = super::run_bytes(address, end, limit);
        let start = m.offset.checked_add(address as usize & (super::PAGE - 1))?;
        Some((m.allocation, start, length))
    }

    #[cfg(test)]
    fn materialize(&mut self, page: u64) {
        let Some(tail) = self.extent_mut(page) else { return };
        if !tail.active(page) {
            return;
        }
        let view = tail.view(page, 0);
        let mapping = Mapping {
            frame: view.frame,
            id: view.id,
            base: tail.base.clone(),
            offset: view.offset,
            allocation: view.allocation,
            ranges: tail.ranges.clone(),
        };
        tail.retired.retire(page);
        self.insert_raw(page, mapping);
    }

    #[cfg(test)]
    pub(super) fn register_range(&mut self, start: u64, end: u64, range: Rc<LogicalRange>) {
        let first = start >> 12;
        let last = (end - 1) >> 12;
        let keys: Vec<_> = self.initial.range(first + 1..)
            .take_while(|(_, r)| r.lo <= last).map(|(&end, _)| end).collect();
        for end in keys {
            let extent = self.initial.get_mut(&end).unwrap();
            // Add the association once when all remaining pages in the run
            // share it. A partial mutation still belongs to the normal
            // page-authority contract and materializes only its intersection.
            if first <= extent.lo && extent.hi <= last + 1 {
                extent.ranges.push(range.clone());
            } else {
                let lo = first.max(extent.lo);
                let hi = (last + 1).min(extent.hi);
                for page in lo..hi {
                    self.materialize(page);
                }
            }
        }
        self.for_each_ordered(first, last, |mapping| mapping.ranges.push(range.clone()));
    }

    fn position(&self, page: u64) -> Option<usize> {
        small_page_position(&self.keys[..self.len], page)
    }

    #[cfg(test)]
    pub(super) fn get(&self, key: &u64) -> Option<&Mapping> {
        self.explicit(key)
    }

    fn explicit(&self, key: &u64) -> Option<&Mapping> {
        if let Some(i) = self.position(*key) {
            self.vals[i].as_ref()
        } else if self.tree.is_empty() {
            None
        } else {
            self.tree_get(key)
        }
    }

    #[inline(never)]
    fn tree_get(&self, key: &u64) -> Option<&Mapping> {
        self.tree.get(key)
    }

    pub(super) fn contains_key(&self, key: &u64) -> bool {
        self.occupied.through(*key) > *key
    }

    #[inline(always)]
    pub(super) fn insert(&mut self, key: u64, value: Mapping, permissions: u8) {
        if let Some(extent) = self.extent_mut(key) {
            extent.retired.retire(key);
        }
        self.occupied.set(key, key + 1, true);
        self.set_rights(key, key + 1, permissions);
        self.insert_raw(key, value);
    }

    fn insert_raw(&mut self, key: u64, value: Mapping) {
        if let Some(i) = self.position(key) {
            self.vals[i] = Some(value);
            return;
        }
        if self.len == SMALL_PAGES || self.tree.contains_key(&key) {
            self.tree.insert(key, value);
            return;
        }
        let i = self.keys[..self.len].partition_point(|&k| k < key);
        self.keys.copy_within(i..self.len, i + 1);
        self.vals[i..=self.len].rotate_right(1);
        self.keys[i] = key;
        self.vals[i] = Some(value);
        self.len += 1;
    }

    /// Revocation needs only the mapping ID and the frame it owned.
    /// An active initial page cannot also have an explicit mapping.
    pub(super) fn remove(&mut self, key: &u64) -> Option<(u32, FrameHandle)> {
        if let Some(extent) = self.extent_mut(*key) {
            if extent.active(*key) {
                let view = extent.view(*key, 0);
                let removed = (view.id, view.frame);
                extent.retired.retire(*key);
                if extent.retired.covers(extent.lo, extent.hi) {
                    let end = extent.hi;
                    self.initial.remove(&end);
                }
                self.vacate(*key);
                return Some(removed);
            }
        }
        let mapping = if let Some(i) = self.position(*key) {
            let value = self.vals[i].take();
            self.keys.copy_within(i + 1..self.len, i);
            self.vals[i..self.len].rotate_left(1);
            self.len -= 1;
            value
        } else {
            self.tree.remove(key)
        }?;
        self.vacate(*key);
        Some((mapping.id, mapping.frame))
    }

    fn vacate(&mut self, page: u64) {
        self.occupied.set(page, page + 1, false);
        self.set_rights(page, page + 1, 0);
    }

    pub(super) fn overlaps(&self, lo: u64, hi: u64) -> bool {
        lo < hi && self.occupied.next(lo).is_some_and(|(start, _)| start < hi)
    }

    pub(super) fn covers(&self, lo: u64, hi: u64) -> bool {
        lo >= hi || self.occupied.through(lo) >= hi
    }

    /// First free block on the caller's original grid. A conflict rules
    /// out every later candidate starting inside this same occupied run.
    pub(super) fn vacant(&self, mut at: u64, pages: u64, limit: u64) -> Option<u64> {
        debug_assert!(pages > 0);
        for (&end, &start) in self.occupied.0.range(at + 1..) {
            if at.checked_add(pages)? <= start { break; }
            if end > at {
                at = at.checked_add((end - at).div_ceil(pages).checked_mul(pages)?)?;
                if at >= limit { return None; }
            }
        }
        (at.checked_add(pages)? <= limit).then_some(at)
    }

    pub(super) fn next_mapped(&self, page: u64) -> Option<(u64, u64)> {
        self.occupied.next(page).map(|(start, end)| (start.max(page), end))
    }

    #[cfg(test)]
    pub(super) fn for_each_ordered(
        &mut self,
        lo: u64,
        hi: u64,
        mut touch: impl FnMut(&mut Mapping),
    ) {
        let mut larger = self.tree.range_mut(lo..=hi).peekable();
        for (&key, value) in self.keys[..self.len].iter().zip(&mut self.vals[..self.len]) {
            if key < lo || key > hi {
                continue;
            }
            while larger.peek().is_some_and(|entry| *entry.0 < key) {
                touch(larger.next().unwrap().1);
            }
            touch(value.as_mut().expect("occupied inline mapping"));
        }
        for (_, mapping) in larger {
            touch(mapping);
        }
    }
}
