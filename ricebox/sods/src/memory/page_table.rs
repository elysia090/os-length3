//! The inline prefix and overflow tree form one ordered map: a guest page
//! has exactly one entry. AddressView shares the same map; it never caches
//! mappings independently of their owner.
use super::Mapping;
use std::collections::BTreeMap;

const SMALL_PAGES: usize = 8;

#[derive(Default)]
pub(super) struct PageTable {
    pub(super) len: usize,
    pub(super) keys: [u64; SMALL_PAGES],
    vals: [Option<Mapping>; SMALL_PAGES],
    pub(super) tree: BTreeMap<u64, Mapping>,
}

#[inline(never)]
fn small_page_position(keys: &[u64], page: u64) -> Option<usize> {
    keys.iter().position(|&key| key == page)
}

impl PageTable {
    fn position(&self, page: u64) -> Option<usize> {
        small_page_position(&self.keys[..self.len], page)
    }

    pub(super) fn get(&self, key: &u64) -> Option<&Mapping> {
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
        if let Some(i) = self.position(*key) {
            self.vals[i].as_mut()
        } else {
            self.tree.get_mut(key)
        }
    }

    pub(super) fn contains_key(&self, key: &u64) -> bool {
        self.get(key).is_some()
    }

    pub(super) fn insert(&mut self, key: u64, value: Mapping) {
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

    pub(super) fn remove(&mut self, key: &u64) -> Option<Mapping> {
        if let Some(i) = self.position(*key) {
            let value = self.vals[i].take();
            self.keys.copy_within(i + 1..self.len, i);
            self.vals[i..self.len].rotate_left(1);
            self.len -= 1;
            value
        } else {
            self.tree.remove(key)
        }
    }

    pub(super) fn overlaps(&self, lo: u64, hi: u64) -> bool {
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
