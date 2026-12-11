//! Same-Image, same-compiler immutable Wasm. The byte slice itself, not its
//! hash, defines equality. There is no guest address, entry slot, or reader
//! in this store. A temporary reservation lives until native completion.
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    rc::Rc,
};

const STORED_COUNT: usize = 1024;
const STORED_BYTES: usize = 16 << 20;
const TEMP_COUNT: usize = 4;
const TEMP_BYTES: usize = 1 << 20;
struct Bytes<S = RandomState> {
    by_value: HashMap<Rc<[u8]>, i32, S>,
    by_id: HashMap<i32, Rc<[u8]>>,
    pending: Vec<u8>,
    next: i32,
    stored: [usize; 2],
    temporary: [usize; 2],
}
impl<S: BuildHasher + Default> Default for Bytes<S> {
    fn default() -> Self {
        Self {
            by_value: HashMap::with_hasher(S::default()),
            by_id: HashMap::new(),
            pending: Vec::new(),
            next: 1,
            stored: [0, 0],
            temporary: [0, 0],
        }
    }
}
impl<S: BuildHasher> Bytes<S> {
    fn input(&mut self, length: usize) -> *mut u8 {
        self.pending.clear();
        if !(1..=STORED_BYTES).contains(&length) || self.pending.try_reserve_exact(length).is_err()
        {
            return std::ptr::null_mut();
        }
        self.pending.resize(length, 0);
        self.pending.as_mut_ptr()
    }
    fn same(&mut self, id: i32) -> bool {
        let input = std::mem::take(&mut self.pending);
        self.by_id.get(&id).is_some_and(|b| b.as_ref() == &*input)
    }
    /// Positive means retained under an actual retained receipt reservation.
    /// Negative means in-flight only. Zero means unindexed, never refused work.
    fn reserve(&mut self, keep: bool) -> i32 {
        let input = std::mem::take(&mut self.pending);
        if input.is_empty() {
            return 0;
        }
        if let Some(&id) = self.by_value.get(input.as_slice()) {
            return id;
        }
        let len = input.len();
        let retain = keep && self.stored[0] < STORED_COUNT && len <= STORED_BYTES - self.stored[1];
        if !retain && (self.temporary[0] >= TEMP_COUNT || len > TEMP_BYTES - self.temporary[1]) {
            return 0;
        }
        let Some(next) = self.next.checked_add(1) else {
            return 0;
        };
        let id = if retain { self.next } else { -self.next };
        self.next = next;
        let data: Rc<[u8]> = Rc::from(input.into_boxed_slice());
        self.by_value.insert(data.clone(), id);
        self.by_id.insert(id, data);
        let total = if retain {
            &mut self.stored
        } else {
            &mut self.temporary
        };
        total[0] += 1;
        total[1] += len;
        id
    }
    fn remove(&mut self, id: i32) {
        let Some(data) = self.by_id.remove(&id) else {
            return;
        };
        let old = self.by_value.remove(&data);
        debug_assert_eq!(old, Some(id));
        let total = if id > 0 {
            &mut self.stored
        } else {
            &mut self.temporary
        };
        total[0] -= 1;
        total[1] -= data.len();
    }
}
thread_local! {static PROGRAMS:RefCell<Bytes>=RefCell::new(Bytes::default());}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn module_input(length: u32) -> *mut u8 {
    PROGRAMS.with_borrow_mut(|d| d.input(length as usize))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn module_same(id: i32) -> u32 {
    PROGRAMS.with_borrow_mut(|d| u32::from(d.same(id)))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn module_reserve(keep: u32) -> i32 {
    PROGRAMS.with_borrow_mut(|d| d.reserve(keep != 0))
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn module_release(id: i32) {
    PROGRAMS.with_borrow_mut(|d| d.remove(id))
}
#[cfg(test)]
#[path = "../../test/unit/catalog/module_bytes.rs"]
mod tests;
