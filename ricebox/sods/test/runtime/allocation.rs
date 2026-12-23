use sods::memory::index::{ByteSource, SpanIndex};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {static TRACK:Cell<bool>=const{Cell::new(false)};static COUNT:Cell<usize>=const{Cell::new(0)};}
struct Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if TRACK.try_with(Cell::get).unwrap_or(false) {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;
#[test]
fn actual_invalidation_allocates_nothing_after_admission() {
    let mut index = SpanIndex::new(64);
    for i in 0..32 {
        index
            .insert(
                i,
                1,
                &[
                    ByteSource {
                        frame: 0,
                        offset: i as u16,
                        mapping: 0,
                    },
                    ByteSource {
                        frame: 0,
                        offset: i as u16 + 1,
                        mapping: 0,
                    },
                ],
            )
            .unwrap();
    }
    TRACK.set(true);
    index.write(0, 0, 16);
    index.remap(0);
    TRACK.set(false);
    assert_eq!(COUNT.get(), 0);
    assert_eq!(index.live(), 0);
    assert_eq!(index.subscriptions(), 0);
    assert_eq!(index.work().invalidated, 32);
}

#[test]
fn empty_index_and_full_invalidation_do_not_allocate() {
    TRACK.set(true);
    let mut index = SpanIndex::new(8192);
    index.remap(0);
    index.write(0, 0, 16);
    TRACK.set(false);
    assert_eq!(COUNT.get(), 0);
    for pc in 0..8192 {
        index.insert(pc, 1, &[ByteSource { frame: 0, offset: 0, mapping: 0 }]).unwrap();
    }
    TRACK.set(true);
    index.write(0, 0, 1);
    index.remap(0);
    TRACK.set(false);
    assert_eq!(COUNT.get(), 0);
    assert_eq!(index.live(), 0);
    assert_eq!(index.work().invalidated, 8192);
}
