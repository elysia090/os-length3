//! Active intervals have independent left and right endpoint orders. Links refer
//! to permanent profile IDs, never movable positions in the dense live pool.
use super::Profile;

// There are at most length distinct profile keys, and length is a u32; even
// at the maximum image size the final zero-based ID is strictly below NONE.
type Id = u32;
const NONE: Id = u32::MAX;
const HEADER: usize = 0;
const END: usize = 1;
const INLINE: usize = 8;
const INDEXED: u8 = u8::MAX;

#[derive(Clone, Copy)]
enum Location {
    List { prev: Id, next: Id },
    Heap(usize),
}
impl Location {
    const SINGLE: Self = Self::List {
        prev: NONE,
        next: NONE,
    };
}

struct Live {
    id: Id,
    at: [Location; 2],
}
struct Side {
    front: Id,
    back: Id,
    exceptions: Vec<Id>,
}
impl Side {
    fn new() -> Self {
        Self {
            front: NONE,
            back: NONE,
            exceptions: Vec::new(),
        }
    }
}

// Both orders are expressed as minima: complementing an unsigned header turns
// the greatest header into the smallest key, without any signed conversion.
fn rank<const S: usize>(p: &[Profile], id: Id) -> u64 {
    let p = &p[id as usize];
    if S == HEADER { !p.header } else { p.backedge }
}

// Shrink only after a large-to-small transition. A single such deletion can
// copy O(live) records. Ordinary list unlinks are constant-time, indexed heap
// updates cost O(log exceptions); the no-exit guard never resizes anything.
fn trim<T>(v: &mut Vec<T>) {
    let floor = v.len().max(16);
    if v.capacity() > floor.saturating_mul(4) {
        v.shrink_to(floor);
    }
}

pub(super) struct ActiveLoops {
    inline: [Id; INLINE],
    inline_count: u8, // INDEXED until the entire active set becomes empty
    nodes: Vec<Live>,
    sides: [Side; 2],
    max_header: u64,
    min_end: u64,
}

impl ActiveLoops {
    pub(super) fn new() -> Self {
        Self {
            inline: [NONE; INLINE],
            inline_count: 0,
            nodes: Vec::new(),
            sides: [Side::new(), Side::new()],
            max_header: 0,
            min_end: u64::MAX,
        }
    }

    fn loc<const S: usize>(&mut self, p: &[Profile], id: Id) -> &mut Location {
        &mut self.nodes[p[id as usize].active.expect("endpoint is live")].at[S]
    }

    fn set_prev<const S: usize>(&mut self, p: &[Profile], id: Id, value: Id) {
        let Location::List { prev, .. } = self.loc::<S>(p, id) else {
            unreachable!()
        };
        *prev = value;
    }

    fn set_next<const S: usize>(&mut self, p: &[Profile], id: Id, value: Id) {
        let Location::List { next, .. } = self.loc::<S>(p, id) else {
            unreachable!()
        };
        *next = value;
    }

    fn put<const S: usize>(&mut self, p: &[Profile], i: usize, id: Id) {
        self.sides[S].exceptions[i] = id;
        *self.loc::<S>(p, id) = Location::Heap(i);
    }

    fn sift_up<const S: usize>(&mut self, p: &[Profile], mut i: usize, id: Id) {
        let key = rank::<S>(p, id);
        while i != 0 {
            let parent = (i - 1) / 4;
            let other = self.sides[S].exceptions[parent];
            if key >= rank::<S>(p, other) {
                break;
            }
            self.put::<S>(p, i, other);
            i = parent;
        }
        self.put::<S>(p, i, id);
    }

    fn sift_down<const S: usize>(&mut self, p: &[Profile], mut i: usize, id: Id) {
        let n = self.sides[S].exceptions.len();
        let key = rank::<S>(p, id);
        // Check for children before multiplying a Wasm32 index by four.
        while n >= 2 && i <= (n - 2) / 4 {
            let a = &self.sides[S].exceptions;
            let first = 4 * i + 1;
            let mut best = first;
            for j in first + 1..first.saturating_add(4).min(n) {
                if rank::<S>(p, a[j]) < rank::<S>(p, a[best]) {
                    best = j;
                }
            }
            let other = a[best];
            if rank::<S>(p, other) >= key {
                break;
            }
            self.put::<S>(p, i, other);
            i = best;
        }
        self.put::<S>(p, i, id);
    }

    fn insert_side<const S: usize>(&mut self, p: &[Profile], id: Id) {
        let front = self.sides[S].front;
        let back = self.sides[S].back;
        let key = rank::<S>(p, id);
        if front == NONE {
            self.sides[S].front = id;
            self.sides[S].back = id;
        } else if key <= rank::<S>(p, front) {
            self.set_next::<S>(p, id, front);
            self.set_prev::<S>(p, front, id);
            self.sides[S].front = id;
        } else if S == END && key >= rank::<S>(p, back) {
            self.set_prev::<S>(p, id, back);
            self.set_next::<S>(p, back, id);
            self.sides[S].back = id;
        } else {
            let i = self.sides[S].exceptions.len();
            self.sides[S].exceptions.push(id);
            self.sift_up::<S>(p, i, id);
        }
    }

    pub(super) fn activate(&mut self, p: &mut [Profile], id: Id) {
        debug_assert!(p[id as usize].active.is_none());
        let n = usize::from(self.inline_count);
        if n < INLINE {
            self.inline[n] = id;
            self.inline_count += 1;
            p[id as usize].active = Some(n);
        } else {
            if n == INLINE {
                // Only a representation change: keep archive counters and both
                // closed endpoints. Rebuild once per nonempty lifetime, even if
                // the size repeatedly oscillates across the threshold.
                for i in 0..INLINE {
                    self.add_indexed(p, self.inline[i]);
                }
                self.inline_count = INDEXED;
            }
            self.add_indexed(p, id);
        }
        self.max_header = self.max_header.max(p[id as usize].header);
        self.min_end = self.min_end.min(p[id as usize].backedge);
    }

    fn add_indexed(&mut self, p: &mut [Profile], id: Id) {
        p[id as usize].active = Some(self.nodes.len());
        self.nodes.push(Live {
            id,
            at: [Location::SINGLE; 2],
        });
        // The destination was examined before activation. A stable observed
        // header therefore extends the ordered list. A reused branch PC might
        // have a different target: insert its saved first header, not that target.
        self.insert_side::<HEADER>(p, id);
        self.insert_side::<END>(p, id);
    }

    fn unlink<const S: usize>(&mut self, p: &[Profile], at: Location) {
        match at {
            Location::List { prev, next } => {
                if prev == NONE {
                    self.sides[S].front = next;
                } else {
                    self.set_next::<S>(p, prev, next);
                }
                if next == NONE {
                    self.sides[S].back = prev;
                } else {
                    self.set_prev::<S>(p, next, prev);
                }
            }
            Location::Heap(i) => {
                let last = self.sides[S].exceptions.pop().expect("heap member");
                if i != self.sides[S].exceptions.len() {
                    if i > 0
                        && rank::<S>(p, last) < rank::<S>(p, self.sides[S].exceptions[(i - 1) / 4])
                    {
                        self.sift_up::<S>(p, i, last);
                    } else {
                        self.sift_down::<S>(p, i, last);
                    }
                }
                trim(&mut self.sides[S].exceptions);
            }
        }
    }

    fn remove(&mut self, p: &mut [Profile], id: Id, slot: usize) {
        let [left, right] = self.nodes[slot].at;
        // Remove both views while their ID still resolves to this node. Other
        // nodes and heaps refer to the identity, so a dense swap fixes one slot.
        self.unlink::<HEADER>(p, left);
        self.unlink::<END>(p, right);
        self.nodes.swap_remove(slot);
        if let Some(moved) = self.nodes.get(slot) {
            p[moved.id as usize].active = Some(slot);
        }
        p[id as usize].active = None;
        p[id as usize].streak = 0;
        trim(&mut self.nodes);
    }

    fn first<const S: usize>(&self, p: &[Profile]) -> Option<(Id, u64)> {
        let side = &self.sides[S];
        let list = side.front;
        let heap = side.exceptions.first().copied();
        let id = if list == NONE {
            heap?
        } else if let Some(top) = heap {
            if rank::<S>(p, top) < rank::<S>(p, list) {
                top
            } else {
                list
            }
        } else {
            list
        };
        Some((id, rank::<S>(p, id)))
    }

    fn bounds(&mut self, p: &[Profile]) {
        self.max_header = self.first::<HEADER>(p).map_or(0, |(_, key)| !key);
        self.min_end = self.first::<END>(p).map_or(u64::MAX, |(_, key)| key);
        if self.nodes.is_empty() {
            self.inline_count = 0;
        }
    }

    fn remove_before<const S: usize>(&mut self, p: &mut [Profile], cut: u64) {
        while let Some((id, key)) = self.first::<S>(p) {
            if key >= cut {
                break;
            } // The interval contains both endpoints.
            self.remove(p, id, p[id as usize].active.expect("indexed profile"));
        }
    }

    // A failed intersection check proves that the only member is outside.
    // Do not re-read that member's endpoints or repair either large index.
    fn clear_single(&mut self, p: &mut [Profile]) {
        let old = &mut p[self.inline[0] as usize];
        old.active = None;
        old.streak = 0;
        self.inline_count = 0;
        self.max_header = 0;
        self.min_end = u64::MAX;
    }

    fn retain_inline(&mut self, p: &mut [Profile], keep: impl Fn(Id, &Profile) -> bool) {
        let mut count = 0;
        let (mut max_header, mut min_end) = (0, u64::MAX);
        for i in 0..usize::from(self.inline_count) {
            let id = self.inline[i];
            let item = &mut p[id as usize];
            if keep(id, item) {
                if i != count {
                    self.inline[count] = id;
                    item.active = Some(count);
                }
                count += 1;
                max_header = max_header.max(item.header);
                min_end = min_end.min(item.backedge);
            } else {
                item.active = None;
                item.streak = 0;
            }
        }
        self.inline_count = count as u8;
        self.max_header = max_header;
        self.min_end = min_end;
    }

    pub(super) fn transfer(&mut self, p: &mut [Profile], destination: u64) {
        if self.max_header <= destination && destination <= self.min_end {
            return;
        }
        if self.inline_count != INDEXED {
            if self.inline_count == 1 {
                self.clear_single(p);
            } else {
                self.retain_inline(p, |_, item| {
                    item.header <= destination && destination <= item.backedge
                });
            }
            return;
        }
        self.remove_before::<HEADER>(p, !destination);
        self.remove_before::<END>(p, destination);
        self.bounds(p);
    }

    pub(super) fn deactivate(&mut self, p: &mut [Profile], id: Id) {
        if let Some(slot) = p[id as usize].active {
            if self.inline_count == INDEXED {
                self.remove(p, id, slot);
                self.bounds(p);
            } else if self.inline_count == 1 {
                self.clear_single(p);
            } else {
                self.retain_inline(p, |other, _| other != id);
            }
        } else {
            p[id as usize].streak = 0;
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        // Indexed mode publishes inline_count = 0 on its final removal.
        self.inline_count == 0
    }

    pub(super) fn clear(&mut self, p: &mut [Profile]) {
        // Every live streak must be reset, but no ordered view will survive.
        // Drop both sides together rather than repairing heaps for every member.
        if self.inline_count != INDEXED {
            for &id in &self.inline[..usize::from(self.inline_count)] {
                let item = &mut p[id as usize];
                item.active = None;
                item.streak = 0;
            }
            self.inline_count = 0;
            self.max_header = 0;
            self.min_end = u64::MAX;
            return;
        }
        self.inline_count = 0;
        for n in &self.nodes {
            p[n.id as usize].active = None;
            p[n.id as usize].streak = 0;
        }
        self.nodes.clear();
        trim(&mut self.nodes);
        for side in &mut self.sides {
            side.front = NONE;
            side.back = NONE;
            side.exceptions.clear();
            trim(&mut side.exceptions);
        }
        self.max_header = 0;
        self.min_end = u64::MAX;
    }
}

#[cfg(test)]
#[path = "../../../test/unit/execution/loop_observation/exits.rs"]
mod tests;
