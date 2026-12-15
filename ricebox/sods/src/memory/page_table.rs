//! Each guest page has one mapping: an explicit row or an unmodified page
//! of an initial contiguous run. AddressView consults this same table.
use super::{FrameHandle, LogicalRange, Mapping, MappingView, initial_tail::InitialTail};
use std::{collections::BTreeMap, rc::Rc};

const SMALL_PAGES: usize = 8;

#[derive(Default)]
pub(super) struct PageTable {
    pub(super) len: usize,
    pub(super) keys: [u64; SMALL_PAGES],
    vals: [Option<Mapping>; SMALL_PAGES],
    pub(super) tree: BTreeMap<u64, Mapping>,
    tail: Option<Box<InitialTail>>,
}

#[inline(never)]
fn small_page_position(keys: &[u64], page: u64) -> Option<usize> {
    keys.iter().position(|&key| key == page)
}

impl PageTable {
    pub(super) fn install_tail(&mut self, tail: InitialTail) {
        debug_assert!(self.tail.is_none());
        self.tail = Some(Box::new(tail));
    }
    #[inline(always)]
    pub(super) fn view(&self, page: u64) -> Option<MappingView<'_>> {
        if let Some(mapping) = self.explicit(&page) {
            return Some(mapping.view());
        }
        let tail = self.tail.as_deref()?;
        if page < tail.lo || page >= tail.hi {
            return None;
        }
        Self::view_initial_page(tail, page)
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn original_read_extent(&self, address: u64, limit: usize) -> Option<(usize, usize, usize)> {
        let tail = self.tail.as_deref()?;
        let page = address >> 12;
        if !tail.retired.unchanged() || page < tail.lo || page >= tail.hi || tail.permissions & super::READ == 0 {
            return None;
        }
        let length = limit.min((tail.hi.checked_mul(super::PAGE as u64)? - address) as usize);
        let last_page = address.checked_add(length.checked_sub(1)? as u64)? >> 12;
        // Existing explicit rows must never be hidden by the initial extent.
        let pages = page..=last_page;
        if self.keys[..self.len].iter().any(|key| pages.contains(key))
            || self.tree.range(pages).next().is_some()
        {
            return None;
        }
        let start = tail.offset.checked_add(usize::try_from(address - tail.lo * super::PAGE as u64).ok()?)?;
        Some((tail.allocation, start, length))
    }

    // Only an address inside the run needs the exception lookup and affine view.
    #[inline(never)]
    fn view_initial_page(tail: &InitialTail, page: u64) -> Option<MappingView<'_>> {
        (!tail.retired.covers(page, page + 1)).then(|| tail.view(page))
    }

    #[inline(never)]
    fn materialize(&mut self, page: u64) {
        let Some(tail) = self.tail.as_mut() else { return };
        if !tail.active(page) {
            return;
        }
        let view = tail.view(page);
        let mapping = Mapping {
            frame: view.frame,
            permissions: view.permissions,
            id: view.id,
            base: tail.base.clone(),
            offset: view.offset,
            allocation: view.allocation,
            ranges: tail.ranges.clone(),
        };
        tail.retired.retire(page);
        self.insert_raw(page, mapping);
    }

    pub(super) fn register_range(&mut self, start: u64, end: u64, range: Rc<LogicalRange>) {
        let first = start >> 12;
        let last = (end - 1) >> 12;
        if let Some(tail) = self.tail.as_mut() {
            if tail.ranges.is_empty() && start == tail.source_lo && end == tail.source_hi {
                // The full pages and partial boundaries share one reservation.
                tail.ranges.push(range.clone());
            } else {
                let lo = first.max(tail.lo);
                let hi = (last + 1).min(tail.hi);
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
        } else {
            self.tree_get(key)
        }
    }

    #[inline(never)]
    fn tree_get(&self, key: &u64) -> Option<&Mapping> {
        self.tree.get(key)
    }

    pub(super) fn get_mut(&mut self, key: &u64) -> Option<&mut Mapping> {
        if self.tail.is_some() {
            self.materialize(*key);
        }
        if let Some(i) = self.position(*key) {
            self.vals[i].as_mut()
        } else {
            self.tree.get_mut(key)
        }
    }

    pub(super) fn contains_key(&self, key: &u64) -> bool {
        self.explicit(key).is_some() || self.tail.as_ref().is_some_and(|t| t.active(*key))
    }

    #[inline(always)]
    pub(super) fn insert(&mut self, key: u64, value: Mapping) {
        if let Some(tail) = self.tail.as_mut()
            && tail.lo <= key && key < tail.hi
        {
            tail.retired.retire(key);
        }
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
        if let Some(tail) = self.tail.as_mut()
            && tail.active(*key)
        {
            let view = tail.view(*key);
            let removed = (view.id, view.frame);
            tail.retired.retire(*key);
            return Some(removed);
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
        Some((mapping.id, mapping.frame))
    }

    pub(super) fn overlaps(&self, lo: u64, hi: u64) -> bool {
        if let Some(tail) = self.tail.as_ref() {
            let start = lo.max(tail.lo);
            let end = hi.min(tail.hi);
            if start < end && !tail.retired.covers(start, end) {
                return true;
            }
        }
        self.keys[..self.len].iter().any(|&key| lo <= key && key < hi)
            || self.tree.range(lo..hi).next().is_some()
    }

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
