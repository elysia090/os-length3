//! Writes follow physical byte intervals; remaps follow owner-local mapping IDs.
//! Sharing an interval shares only geometry, never fetch authority. Each live
//! placement owns both subscriptions so either event can retire it precisely.
mod arena;
mod physical;
use arena::{Arena, Id, NONE};
use physical::{Interval, PhysicalIndex};

const PAGE: usize = 4096;
const MAX_INSTRUCTION: usize = 15;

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
    marked: u64,
    rule: u32,
    pc: u64,
    first: Id,
}
impl Default for Slot {
    fn default() -> Self {
        Self {
            generation: 0,
            live: false,
            marked: 0,
            rule: 0,
            pc: 0,
            first: NONE,
        }
    }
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
    free: Vec<Id>,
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
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0 && capacity < u16::MAX as usize);
        Self {
            slots: (0..capacity).map(|_| Slot::default()).collect(),
            free: (0..capacity as Id).rev().collect(),
            physical: PhysicalIndex::default(),
            maps: Vec::new(),
            members: Arena::default(),
            scratch: Vec::with_capacity(capacity),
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
        if self.free.is_empty() {
            self.make_slot()?;
        }
        let id = self.free.pop()?;
        let generation = self.slots[id as usize].generation.checked_add(1)?;
        self.slots[id as usize] = Slot {
            generation,
            live: true,
            rule,
            pc,
            ..Slot::default()
        };
        Some((id, generation))
    }

    #[cold]
    #[inline(never)]
    fn make_slot(&mut self) -> Option<()> {
        while self.free.is_empty() {
            let mut victim = None;
            for _ in 0..self.slots.len() {
                let i = self.next_victim;
                self.next_victim = (i + 1) % self.slots.len();
                if self.slots[i].live {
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
            Head::Mapping(m) => self.maps[m as usize],
        }
    }
    fn set_head(&mut self, h: Head, id: Id) {
        match h {
            Head::Physical(class) => self.physical.set_head(class, id),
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
            match link.head {
                Head::Physical(class) => {
                    let r = self.physical.interval(class);
                    self.logical_memberships -= usize::from(r.end - r.start);
                    self.physical.release_if_empty(class);
                }
                Head::Mapping(_) => self.logical_memberships -= 1,
            }
            id = link.next_in_slot;
        }
        let s = &mut self.slots[slot as usize];
        s.live = false;
        s.first = NONE;
        if s.generation != u32::MAX {
            self.free.push(slot);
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
        if bytes != 0 {
            let (end, wrap) = self.write_generation.overflowing_add(u64::from(bytes));
            if wrap {
                self.write_generation = u64::MAX;
                self.begin();
            } else {
                self.scratch.clear();
            }
            self.write_generation = end + u64::from(wrap);
        }
        true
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
mod adaptive_tests{
    use super::*;
    #[test]
    fn adaptive_replaces_then_promotes_on_seventeenth_distinct_key(){
        for stride in [1,4096]{
            let mut r=RelImage::<u64>::new_adaptive(100_000);
            for i in 0..16 {assert!(r.set(i*stride,u64::from(i)));}
            for it in 0..300 {assert!(r.set(3*stride,it));}
            assert_eq!(r.get(3*stride),Some(299));
            assert!(!r.set(100_000,11));assert_eq!(r.get(100_000),None);
            assert_eq!(r.allocated_pages(),0);assert_eq!(r.pages.capacity(),0);assert!(!r.spilled);
            assert!(r.set(16*stride,16));assert!(r.spilled);
            for i in 0..=16 {assert_eq!(r.get(i*stride),Some(if i==3{299}else{u64::from(i)}));}
            assert_eq!(r.allocated_pages(),if stride==1 {1}else{17});
        }
    }
    #[test]
    fn public_leaf_count_and_unsigned_limits(){
        let mut r=RelImage::new(100000);r.set(4095,7);r.set(4096,9);assert_eq!(r.allocated_pages(),2);
        let mut m=RelImage::new_adaptive(u32::MAX);
        assert!(m.set(u32::MAX-1,9));assert_eq!(m.get(u32::MAX-1),Some(9));assert!(!m.set(u32::MAX,4));
        for i in 0..16{assert!(m.set(i,i));} assert_eq!(m.get(u32::MAX-1),Some(9));assert_eq!(m.allocated_pages(),2);
        let mut z=RelImage::new_adaptive(0);assert!(!z.set(0,99));assert_eq!(z.get(0),None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrap_retires_a_slot() {
        let mut s = SpanIndex::new(1);
        s.slots[0].generation = u32::MAX - 1;
        let h = s
            .insert(
                1,
                3,
                &[ByteSource {
                    frame: 0,
                    offset: 0,
                    mapping: 0,
                }],
            )
            .unwrap();
        s.invalidate(h);
        assert!(
            s.insert(
                1,
                3,
                &[ByteSource {
                    frame: 0,
                    offset: 0,
                    mapping: 0
                }]
            )
            .is_none()
        );
        assert_eq!(s.get(h), None);
    }
    #[test]
    fn write_generation_wrap_is_exact() {
        let mut s = SpanIndex::new(2);
        let h = s
            .insert(
                1,
                3,
                &[ByteSource {
                    frame: 0,
                    offset: 0,
                    mapping: 0,
                }],
            )
            .unwrap();
        s.write_generation = u64::MAX;
        s.write(0, 0, 1);
        assert_eq!(s.get(h), None);
        assert_eq!(s.work.invalidated, 1);
    }
}

#[cfg(test)]
mod physical_tests;


#[cfg(test)]
mod unobserved_file_frame_tests {
    use super::*;
    fn raised(start: u64) -> (SpanIndex, SpanHandle) {
        let mut v = SpanIndex::new(4);
        let h = v.insert(0, 4, &[ByteSource{frame:7,offset:4,mapping:1}]).unwrap();
        v.write_generation=start;
        (v,h)
    }
    #[test]
    fn other_frames_remain_watched_across_batched_bytes_and_wrap() {
        for epoch in [0, 15, u64::MAX-4096, u64::MAX-4, u64::MAX] {
            for n in [0u16, 1, 2, 16, 4080, 4096] {
                let (mut a,ha)=raised(epoch);let (mut b,hb)=raised(epoch);
                for i in 0..n {a.write(8,i,1);}
                assert!(b.advance_if_unwatched_frame(8,n));
                assert_eq!(a.write_generation,b.write_generation);
                assert_eq!(a.work(),b.work());
                assert!(!b.advance_if_unwatched_frame(7,n));
                a.write(7,4,1);b.write(7,4,1);
                assert_eq!(a.get(ha),b.get(hb));assert_eq!(a.work(),b.work());
            }
        }
    }
}
