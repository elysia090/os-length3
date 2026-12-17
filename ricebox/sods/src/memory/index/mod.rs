//! Writes follow physical byte intervals; remaps follow owner-local mapping IDs.
//! Sharing an interval shares only geometry, never fetch authority. Each live
//! placement owns both subscriptions so either event can retire it precisely.
mod arena;
mod physical;
use arena::{Arena, Id, NONE};
use physical::{Interval, PhysicalIndex};

const PAGE: usize = 4096;
const MAX_INSTRUCTION: usize = 15;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct CodeIndexOwner(std::rc::Weak<()>);

#[cfg(any(target_arch = "wasm32", test))]
impl CodeIndexOwner {
    pub(crate) fn matches(&self, index: &SpanIndex) -> bool {
        index.code_owner.as_ref().is_some_and(|owner| self.0.as_ptr() == std::rc::Rc::as_ptr(owner))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpanHandle {
    slot: u32,
    generation: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteSource {
    pub frame: u32,
    pub offset: u16,
    pub mapping: u32,
}

#[derive(Clone, Copy)]
enum Head {
    /// A class is physical geometry only. This placement keeps its own mapping.
    Physical(Id),
    #[cfg(any(target_arch = "wasm32", test))]
    CodeFrame(u32),
    Mapping(u32),
}
#[derive(Clone, Copy)]
struct Membership {
    head: Head,
    slot: Id,
    previous: Id,
    next: Id,
    next_in_slot: Id,
}
struct Slot {
    generation: u32,
    live: bool,
    pinned: bool,
    marked: u64,
    rule: u32,
    pc: u64,
    // First membership when live; next recyclable slot after unlinking.
    first: Id,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidationWork {
    /// Exact-byte buckets actually visited after filtering.
    pub watched_bytes: u64,
    /// Placement membership visits (physical or mapping).
    pub visits: u64,
    pub invalidated: u64,
    pub evictions: u64,
    // Extra structural probes are for tests, not instructions in shipped Wasm.
    #[cfg(test)]
    lines: u64,
    #[cfg(test)]
    coverage_edges: u64,
    #[cfg(test)]
    classes: u64,
}

/// An index belongs to one runtime. A retained rule or physical interval never
/// conveys another placement's execute permission. At most 15 physical runs
/// and two mappings belong to any instruction; normal contiguous runs need one
/// physical membership per page. The worklist is sized at admission, not write.
pub struct SpanIndex {
    slots: Vec<Slot>,
    #[cfg(any(target_arch = "wasm32", test))]
    code_owner: Option<std::rc::Rc<()>>,
    capacity: usize,
    pinned: usize,
    free: Id,
    physical: PhysicalIndex,
    maps: Vec<Id>,
    members: Arena<Membership>,
    scratch: Vec<Id>,
    logical_memberships: usize,
    write_generation: u64,
    next_victim: usize,
    work: InvalidationWork,
}
impl SpanIndex {
    /// Capacity limits admitted placements, not memory reserved at launch.
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0 && capacity < u16::MAX as usize);
        Self {
            slots: Vec::new(),
            #[cfg(any(target_arch = "wasm32", test))]
            code_owner: None,
            capacity,
            pinned: 0,
            free: NONE,
            physical: PhysicalIndex::default(),
            maps: Vec::new(),
            members: Arena::default(),
            scratch: Vec::new(),
            logical_memberships: 0,
            write_generation: 0,
            next_victim: 0,
            work: InvalidationWork::default(),
        }
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn watches_frame(&self, frame: u32) -> bool {
        self.physical.watches_frame(frame)
    }
    pub fn work(&self) -> InvalidationWork {
        self.work
    }
    pub fn get(&self, h: SpanHandle) -> Option<u32> {
        self.slots
            .get(h.slot as usize)
            .filter(|s| s.live && s.generation == h.generation)
            .map(|s| s.rule)
    }
    /// Recheck the source at each actual instruction byte in program order,
    /// including the second page. The external check takes the physical source
    /// token; native mapping subscriptions are held and revoked separately.
    pub fn authorize(&self, h: SpanHandle, mut check: impl FnMut(u64, ByteSource) -> bool) -> bool {
        if self.get(h).is_none() {
            return false;
        }
        let slot = &self.slots[h.slot as usize];
        let mut next = slot.first;
        let mut offset = 0;
        while next != NONE {
            let link = self.members[next];
            if let Head::Physical(class) = link.head {
                let r = self.physical.interval(class);
                for byte in r.start..r.end {
                    let Some(address) = slot.pc.checked_add(offset) else {
                        return false;
                    };
                    if !check(
                        address,
                        ByteSource {
                            frame: r.frame,
                            offset: byte,
                            mapping: r.frame,
                        },
                    ) {
                        return false;
                    }
                    offset += 1;
                }
            }
            next = link.next_in_slot;
        }
        true
    }
    /// Private decode-to-index path: a first-window certificate covers only
    /// bytes consumed within the same authority-checked resident page. All
    /// other inputs (including every external reader) keep normal validation.
    pub(crate) fn insert_fast(&mut self, pc: u64, resolved: &crate::rule::Resolved) -> Option<SpanHandle> {
        if resolved.contiguous {
            self.insert_contiguous(pc, resolved.id, resolved.sources[0], resolved.length)
        } else {
            self.insert(pc, resolved.id, &resolved.sources[..usize::from(resolved.length)])
        }
    }
    pub fn insert(&mut self, pc: u64, rule: u32, bytes: &[ByteSource]) -> Option<SpanHandle> {
        let first = *bytes.first()?;
        let len = bytes.len();
        if len <= MAX_INSTRUCTION && usize::from(first.offset) + len <= PAGE
            && bytes[1..].iter().enumerate().all(|(i, b)| {
                b.mapping == first.mapping && b.frame == first.frame
                    && usize::from(b.offset) == usize::from(first.offset) + i + 1
            })
        {
            return self.insert_contiguous(pc, rule, first, len as u8);
        }
        self.insert_fragmented(pc, rule, bytes)
    }
    /// Issue the stable subscription-store identity only when a cut needs it.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn code_owner(&mut self) -> CodeIndexOwner {
        CodeIndexOwner(std::rc::Rc::downgrade(self.code_owner.get_or_insert_with(|| std::rc::Rc::new(()))))
    }

    /// One generation receipt for a source page. Physical frame writes
    /// revoke it even through an alias; mapping changes revoke it even if
    /// the new mapping contains identical bytes. No per-byte memberships.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn insert_code_page(&mut self, pc: u64, first: ByteSource) -> Option<SpanHandle> {
        // A published cut needs durable authority. Reserve one slot for
        // ordinary placement progress, and never evict to acquire a lease.
        if self.pinned >= self.capacity - 1 || self.free == NONE && self.slots.len() == self.capacity {
            return None;
        }
        let (id, generation) = self.new_slot(pc, u32::MAX)?;
        self.slots[id as usize].pinned = true;
        self.pinned += 1;
        self.subscribe_map(id, first.mapping);
        self.subscribe(id, Head::CodeFrame(first.frame));
        self.logical_memberships += 2;
        Some(SpanHandle { slot: id, generation })
    }

    #[inline]
    fn insert_contiguous(&mut self, pc: u64, rule: u32, first: ByteSource, len: u8) -> Option<SpanHandle> {
        let (id, generation) = self.new_slot(pc, rule)?;
        self.subscribe_map(id, first.mapping);
        let class = self.physical.intern(Interval {
            frame: first.frame,
            start: first.offset,
            end: first.offset + u16::from(len),
        });
        self.subscribe(id, Head::Physical(class));
        self.logical_memberships += usize::from(len) + 1;
        Some(SpanHandle { slot: id, generation })
    }

    #[inline(never)]
    fn insert_fragmented(&mut self, pc: u64, rule: u32, bytes: &[ByteSource]) -> Option<SpanHandle> {
        if bytes.is_empty()
            || bytes.len() > MAX_INSTRUCTION
            || bytes.iter().any(|b| usize::from(b.offset) >= PAGE)
        {
            return None;
        }
        let mut maps = [0; 2];
        let mut n = 0;
        for b in bytes {
            if !maps[..n].contains(&b.mapping) {
                if n == 2 {
                    return None;
                }
                maps[n] = b.mapping;
                n += 1;
            }
        }
        let (id, generation) = self.new_slot(pc, rule)?;
        for &m in &maps[..n] {
            self.subscribe_map(id, m);
        }
        // Prepending runs in reverse leaves their original byte order intact,
        // including non-contiguous aliases accepted by the public index.
        let mut end = bytes.len();
        while end > 0 {
            let mut start = end - 1;
            while start > 0 {
                let (a, b) = (bytes[start - 1], bytes[start]);
                if a.frame != b.frame || a.mapping != b.mapping || a.offset + 1 != b.offset {
                    break;
                }
                start -= 1;
            }
            let a = bytes[start];
            let b = bytes[end - 1];
            let class = self.physical.intern(Interval {
                frame: a.frame,
                start: a.offset,
                end: b.offset + 1,
            });
            self.subscribe(id, Head::Physical(class));
            end = start;
        }
        self.logical_memberships += bytes.len() + n;
        Some(SpanHandle {
            slot: id,
            generation,
        })
    }
    fn subscribe_map(&mut self, id: Id, m: u32) {
        if self.maps.len() <= m as usize {
            self.maps.resize(m as usize + 1, NONE);
        }
        self.subscribe(id, Head::Mapping(m));
    }

    fn new_slot(&mut self, pc: u64, rule: u32) -> Option<(Id, u32)> {
        if self.free == NONE && self.slots.len() == self.capacity {
            self.evict_slot()?;
        }
        if self.free == NONE {
            let id = self.slots.len() as Id;
            if self.slots.len() == self.slots.capacity() {
                self.grow_placement_buffers();
            }
            self.slots.push(Slot { generation: 1, live: true, pinned: false, marked: 0, rule, pc, first: NONE });
            return Some((id, 1));
        }
        let id = self.free;
        let slot = &mut self.slots[id as usize];
        let generation = slot.generation.checked_add(1)?;
        self.free = slot.first;
        *slot = Slot { generation, live: true, pinned: false, marked: 0, rule, pc, first: NONE };
        Some((id, generation))
    }

    #[cold]
    #[inline(never)]
    fn grow_placement_buffers(&mut self) {
        self.slots.reserve(1);
        let limit = self.slots.capacity().min(self.capacity);
        // A write can collect every created slot once. Provision that
        // worklist before publishing any newly admitted placements.
        self.scratch.reserve_exact(limit - self.scratch.len());
    }

    #[cold]
    #[inline(never)]
    fn evict_slot(&mut self) -> Option<()> {
        while self.free == NONE {
            let mut victim = None;
            for _ in 0..self.slots.len() {
                let i = self.next_victim;
                self.next_victim = (i + 1) % self.slots.len();
                if self.slots[i].live && !self.slots[i].pinned {
                    victim = Some(i as Id);
                    break;
                }
            }
            self.remove(victim?, true);
        }
        Some(())
    }

    fn head(&self, h: Head) -> Id {
        match h {
            Head::Physical(class) => self.physical.head(class),
            #[cfg(any(target_arch = "wasm32", test))]
            Head::CodeFrame(frame) => self.physical.code_head(frame),
            Head::Mapping(m) => self.maps[m as usize],
        }
    }
    fn set_head(&mut self, h: Head, id: Id) {
        match h {
            Head::Physical(class) => self.physical.set_head(class, id),
            #[cfg(any(target_arch = "wasm32", test))]
            Head::CodeFrame(frame) => self.physical.set_code_head(frame, id),
            Head::Mapping(m) => self.maps[m as usize] = id,
        }
    }
    fn subscribe(&mut self, slot: Id, head: Head) {
        let next = self.head(head);
        let id = self.members.add(Membership {
            head,
            slot,
            previous: NONE,
            next,
            next_in_slot: self.slots[slot as usize].first,
        });
        if next != NONE {
            self.members[next].previous = id
        }
        self.set_head(head, id);
        self.slots[slot as usize].first = id;
    }
    // Retire both reverse links before reusing a slot: neither index may keep
    // a dead placement, even when only one physical interval was touched.
    fn remove(&mut self, slot: Id, eviction: bool) {
        if !self.slots[slot as usize].live {
            return;
        }
        let mut id = self.slots[slot as usize].first;
        while id != NONE {
            let link = self.members.take(id);
            if link.previous == NONE {
                self.set_head(link.head, link.next);
            } else {
                self.members[link.previous].next = link.next;
            }
            if link.next != NONE {
                self.members[link.next].previous = link.previous;
            }
            if let Head::Physical(class) = link.head {
                let r = self.physical.interval(class);
                self.logical_memberships -= usize::from(r.end - r.start);
                self.physical.release_if_empty(class);
            } else {
                self.logical_memberships -= 1;
            }
            id = link.next_in_slot;
        }
        let s = &mut self.slots[slot as usize];
        if s.pinned {
            debug_assert!(!eviction);
            s.pinned = false;
            self.pinned -= 1;
        }
        s.live = false;
        s.first = NONE;
        if s.generation != u32::MAX {
            s.first = self.free;
            self.free = slot;
        }
        if eviction {
            self.work.evictions += 1;
        } else {
            self.work.invalidated += 1;
        }
    }
    fn begin(&mut self) {
        self.scratch.clear();
        // Class and placement stamps share one epoch. Clear both on wrap so a
        // recycled epoch cannot suppress a real dependency.
        if self.write_generation == u64::MAX {
            for s in &mut self.slots {
                s.marked = 0;
            }
            self.physical.clear_stamps();
            self.write_generation = 1;
        } else {
            self.write_generation += 1;
        }
    }
    /// Unlink only after all walks complete: on overlapping writes the same
    /// placement or interval may occur in more than one list.
    fn collect(
        mut id: Id,
        members: &Arena<Membership>,
        slots: &mut [Slot],
        epoch: u64,
        out: &mut Vec<Id>,
        visits: &mut u64,
    ) {
        while id != NONE {
            let link = members[id];
            let slot = &mut slots[link.slot as usize];
            *visits += 1;
            // Distinct intervals may lead to this owner; retire it only once.
            if slot.marked != epoch {
                slot.marked = epoch;
                out.push(link.slot);
            }
            id = link.next;
        }
    }
    fn finish(&mut self) {
        for i in 0..self.scratch.len() {
            self.remove(self.scratch[i], false);
        }
    }
    /// Commit the original byte epochs only when this particular physical frame
    /// has no subscribers. Other live or aliased frames remain fully watched.
    pub(crate) fn advance_if_unwatched_frame(&mut self, frame: u32, bytes: u16) -> bool {
        if self.physical.watches_frame(frame) { return false; }
        self.advance_unobserved_writes(u64::from(bytes));
        true
    }
    pub(crate) fn advance_unobserved_writes(&mut self, count: u64) {
        if count != 0 {
            let (end, wrap) = self.write_generation.overflowing_add(count);
            if wrap {
                self.write_generation = u64::MAX;
                self.begin();
            } else {
                self.scratch.clear();
            }
            self.write_generation = end + u64::from(wrap);
        }
    }
    pub fn write(&mut self, frame: u32, first: u16, length: usize) {
        assert!(usize::from(first) <= PAGE && length <= PAGE - usize::from(first));
        if length == 0 {
            return;
        }
        self.begin();
        let epoch = self.write_generation;
        let mut visits = 0;
        self.physical.touched(
            Interval {
                frame,
                start: first,
                end: first + length as u16,
            },
            epoch,
            &mut self.work,
            |id| {
                Self::collect(
                    id,
                    &self.members,
                    &mut self.slots,
                    epoch,
                    &mut self.scratch,
                    &mut visits,
                );
            },
        );
        self.work.visits += visits;
        self.finish();
    }
    pub fn remap(&mut self, mapping: u32) {
        self.begin();
        let head = self.maps.get(mapping as usize).copied().unwrap_or(NONE);
        Self::collect(
            head,
            &self.members,
            &mut self.slots,
            self.write_generation,
            &mut self.scratch,
            &mut self.work.visits,
        );
        self.finish();
    }
    pub fn live(&self) -> usize {
        self.slots.iter().filter(|s| s.live).count()
    }
    /// Logical byte + mapping subscriptions, not the number of stored edges.
    pub fn subscriptions(&self) -> usize {
        self.logical_memberships
    }
    pub fn invalidate(&mut self, h: SpanHandle) {
        if self.get(h).is_some() {
            self.remove(h.slot, false);
        }
    }
    pub fn pc(&self, h: SpanHandle) -> Option<u64> {
        self.get(h).map(|_| self.slots[h.slot as usize].pc)
    }
}

/// Small product images usually touch only a few PCs. Larger cases fall back
/// to the original two-level table. Public new() keeps its actual physical
/// allocated-leaf measurements; the internal empty owner opts in separately.
const REL_INLINE: usize=16;
#[inline(never)]
fn rel_find_inline(keys:&[u32;REL_INLINE],len:u8,k:u32)->i32 {
    let mut i=0;while i<usize::from(len){if keys[i]==k{return i as i32;}i+=1;}-1
}
pub struct RelImage<T:Copy>{
    length:u32, inline_len:u8, spilled:bool,
    inline_keys:[u32;REL_INLINE], inline_vals:[core::mem::MaybeUninit<T>;REL_INLINE],
    pages:Vec<Option<Box<[Option<T>]>>>,
}
impl<T:Copy> RelImage<T>{
    pub fn new(length:u32)->Self{
        let mut img=Self::new_adaptive(length);
        img.pages.resize_with((length as usize).div_ceil(PAGE),||None);
        img.spilled=true;img
    }
    pub(crate) fn new_adaptive(length:u32)->Self{
        Self{length,inline_len:0,spilled:false,inline_keys:[0;REL_INLINE],
             inline_vals:[const {core::mem::MaybeUninit::uninit()};REL_INLINE],pages:Vec::new()}
    }
    pub(crate) fn contains_offset(&self,k:u32)->bool{k<self.length}
    #[inline]
    pub fn get(&self,k:u32)->Option<T>{
        if k>=self.length{return None;}
        if !self.spilled{
            let i=rel_find_inline(&self.inline_keys,self.inline_len,k);
            return (i>=0).then(|| {
                // SAFETY: rel_find_inline returns only a live prefix slot;
                // values are written before the corresponding inline_len grows.
                unsafe{self.inline_vals[i as usize].assume_init()}
            });
        }
        self.get_paged(k)
    }
    #[inline(never)]
    pub fn set(&mut self,k:u32,v:T)->bool{
        if k>=self.length{return false;}
        if !self.spilled {
            let i=rel_find_inline(&self.inline_keys,self.inline_len,k);
            if i>=0 {self.inline_vals[i as usize].write(v);return true;}
            if usize::from(self.inline_len)<REL_INLINE{
                let i=usize::from(self.inline_len);self.inline_keys[i]=k;self.inline_vals[i].write(v);self.inline_len+=1;return true;
            }
        }
        self.set_paged(k,v);true
    }
    #[cold] #[inline(never)]
    fn get_paged(&self,k:u32)->Option<T>{let p=self.pages.get((k as usize)>>12)?.as_ref()?;p[k as usize & (PAGE-1)]}
    #[cold] #[inline(never)]
    fn set_paged(&mut self,k:u32,v:T){
        if !self.spilled{
            self.pages.resize_with((self.length as usize).div_ceil(PAGE),||None);
            for i in 0..usize::from(self.inline_len){
                let key=self.inline_keys[i] as usize;
                let p=self.pages[key>>12].get_or_insert_with(||vec![None;PAGE].into_boxed_slice());
                // SAFETY: all values before inline_len were initialized by set.
                p[key & (PAGE-1)]=Some(unsafe{self.inline_vals[i].assume_init()});
            }
            self.spilled=true;
        }
        let p=self.pages[(k as usize)>>12].get_or_insert_with(||vec![None;PAGE].into_boxed_slice());
        p[k as usize & (PAGE-1)]=Some(v);
    }
    /// Physical 4Ki-entry leaves only; the inline set allocates no leaves.
    pub fn allocated_pages(&self)->usize{self.pages.iter().filter(|p|p.is_some()).count()}
}

#[cfg(test)]
#[path = "../../../test/unit/memory/index/adaptive.rs"]
mod adaptive_tests;

#[cfg(test)]
#[path = "../../../test/unit/memory/index.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../test/unit/memory/index/physical.rs"]
mod physical_tests;


#[cfg(test)]
#[path = "../../../test/unit/memory/index/unobserved_file_frame.rs"]
mod unobserved_file_frame_tests;
