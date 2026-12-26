//! Stable, private indices. Freeing a link never allocates.
use std::ops::{Index, IndexMut};

pub(super) type Id = u32;
pub(super) const NONE: Id = Id::MAX;

enum Item<T> {
    Live(T),
    Free(Id),
}

pub(super) struct Arena<T> {
    items: Vec<Item<T>>,
    free: Id,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            free: NONE,
        }
    }
}

impl<T> Arena<T> {
    pub(super) fn reserve_total(&mut self, count: usize) {
        let _ = self.items.try_reserve_exact(count.saturating_sub(self.items.len()));
    }

    pub fn add(&mut self, value: T) -> Id {
        if self.free == NONE {
            // All arenas are bounded by 17 links per live placement.
            let id = Id::try_from(self.items.len()).expect("link arena capacity");
            assert_ne!(id, NONE);
            self.items.push(Item::Live(value));
            id
        } else {
            let id = self.free;
            let Item::Free(next) =
                std::mem::replace(&mut self.items[id as usize], Item::Live(value))
            else {
                unreachable!()
            };
            self.free = next;
            id
        }
    }
    pub fn take(&mut self, id: Id) -> T {
        let Item::Live(value) =
            std::mem::replace(&mut self.items[id as usize], Item::Free(self.free))
        else {
            unreachable!()
        };
        self.free = id;
        value
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut().filter_map(|v| match v {
            Item::Live(value) => Some(value),
            Item::Free(_) => None,
        })
    }
}
impl<T> Index<Id> for Arena<T> {
    type Output = T;
    fn index(&self, id: Id) -> &T {
        let Item::Live(v) = &self.items[id as usize] else {
            unreachable!()
        };
        v
    }
}
impl<T> IndexMut<Id> for Arena<T> {
    fn index_mut(&mut self, id: Id) -> &mut T {
        let Item::Live(v) = &mut self.items[id as usize] else {
            unreachable!()
        };
        v
    }
}
#[cfg(test)]
impl<T> Arena<T> {
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter().filter_map(|s| match s {
            Item::Live(v) => Some(v),
            Item::Free(_) => None,
        })
    }
    pub fn live(&self) -> usize {
        self.iter().count()
    }
}
