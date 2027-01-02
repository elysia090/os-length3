//! Every placement records the exact runs used to fetch it. Install reverse
//! links only for owners that deliver writes and remaps to this index.
//! Epoch owners supply forward runs in fetch order. Uniform page rights
//! can be revalidated once per distinct translation.
mod arena;
mod physical;
use arena::{Arena, Id, NONE};
use crate::arch::x86::fetch::MAX_INSTRUCTION;
use crate::mem::{ExecutePage, Memory, PAGE, PAGE_SHIFT};
use std::{cell::Cell, collections::{BTreeMap, HashMap, HashSet}};
use physical::{Interval, PhysicalIndex};
use std::num::NonZeroU32;

pub(crate) struct CodeIndexOwner(std::rc::Weak<()>);

impl CodeIndexOwner {
    pub(crate) fn matches(&self, index: &SpanIndex) -> bool {
        index.code_owner.as_ref().is_some_and(|owner| self.0.as_ptr() == std::rc::Rc::as_ptr(owner))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpanHandle {
    slot: u32,
    generation: NonZeroU32,
    // Decoding belongs to the exact start. Only its permission and
    // lifetime can be shared with other starts on the same page.
    rule: u32,
    offset: u16,
    length: u16,
}

impl SpanHandle {
    /// One live slot and generation are one execution permission. Distinct
    /// offsets can share it only when place() proved the entire page.
    #[inline]
    pub(crate) fn shares_grant(self, other: Self) -> bool {
        self.slot == other.slot && self.generation == other.generation
    }

    fn exact(slot: Id, generation: NonZeroU32, rule: u32) -> Self {
        Self { slot, generation, rule, offset: 0, length: 0 }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteSource {
    pub frame: u32,
    pub offset: u16,
    pub mapping: u32,
}

#[derive(Clone, Copy)]
enum Head {
    Physical(Id, u32),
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
// Only local owners need a reverse list and its de-duplication stamp.
// An epoch owner keeps the first run next to the handle. A split
// instruction stores only its remaining runs in the forward list.
#[derive(Clone, Copy)]
enum Tracking {
    Watched { marked: u64 },
    Observed(Interval, u32),
    Page(ExecutePage),
}

struct Slot {
    generation: u32,
    live: bool,
    pinned: bool,
    bound: bool,
    used: Cell<bool>,
    retained: bool,
    // One pair of links, in at most one replacement ring.
    previous: Id,
    next: Id,
    tracking: Tracking,
    epoch: u64,
    pc: u64,
    // Head of the corresponding list, or the free list after retirement.
    first: Id,
}

/// Both replacement queues borrow the links in the same slot arena.
/// Moving a slot changes neither its generation nor its subscriptions.
struct Ring {
    head: Id,
    len: usize,
}

impl Ring {
    fn new() -> Self { Self { head: NONE, len: 0 } }

    fn push(&mut self, slots: &mut [Slot], id: Id) {
        if self.head == NONE {
            self.head = id;
            slots[id as usize].previous = id;
            slots[id as usize].next = id;
        } else {
            let tail = slots[self.head as usize].previous;
            slots[id as usize].next = self.head;
            slots[id as usize].previous = tail;
            slots[tail as usize].next = id;
            slots[self.head as usize].previous = id;
        }
        self.len += 1;
    }

    fn unlink(&mut self, slots: &mut [Slot], id: Id) {
        let s = &slots[id as usize];
        let (prev, next) = (s.previous, s.next);
        if next == id {
            self.head = NONE;
        } else {
            slots[prev as usize].next = next;
            slots[next as usize].previous = prev;
            if self.head == id { self.head = next; }
        }
        self.len -= 1;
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
    pub(crate) lines: u64,
    #[cfg(test)]
    coverage_edges: u64,
    #[cfg(test)]
    classes: u64,
}

const UPPER_STEP: u64 = 1 << 32;

/// An index belongs to one runtime. A retained rule or physical interval never
/// conveys another placement's execute permission. At most 15 physical runs
/// and two mappings belong to any instruction; normal contiguous runs need one
/// physical membership per page. The worklist is sized at admission, not write.
pub struct SpanIndex {
    slots: Vec<Slot>,
    code_owner: Option<std::rc::Rc<()>>,
    capacity: usize,
    pinned: usize,
    free: Id,
    physical: PhysicalIndex,
    maps: BTreeMap<u32, Id>,
    pages: HashMap<ExecutePage, Id>,
    members: Arena<Membership>,
    overflow: Arena<(Interval, u32, Id)>,
    scratch: Vec<Id>,
    logical_memberships: usize,
    write_generation: u64,
    watch_epoch: u64,
    code_epoch: u64,
    revision: u64,
    clock: Ring,
    protected: Ring,
    live: usize,
    watch_writes: bool,
    work: InvalidationWork,
}
/// Retain permission evidence only at the granularity the owner promises.
/// The plan already holds the exact slot generations in either case.
pub(crate) enum Permissions {
    Runs,
    Pages { pages: Vec<ExecutePage>, slots: Vec<SpanHandle> },
}

impl Permissions {
    fn receipts<'a>(&'a self, deps: &'a [SpanHandle]) -> &'a [SpanHandle] {
        match self {
            Self::Runs => deps,
            Self::Pages { slots, .. } => slots,
        }
    }

    pub(crate) fn recheck(
        &self, index: &SpanIndex, memory: &Memory, deps: &[SpanHandle],
        remapped: bool, replaced: bool, checks: &mut u64,
    ) -> bool {
        if remapped {
            match self {
                Self::Runs => {
                    // Checking runs also checks the generation of each slot.
                    *checks += deps.len() as u64;
                    return index.permits_runs(deps, memory);
                }
                Self::Pages { pages, .. } => {
                    *checks += pages.len() as u64;
                    if !pages.iter().all(|p| p.permitted(memory)) {
                        return false;
                    }
                }
            }
        }
        if replaced {
            let deps = self.receipts(deps);
            *checks += deps.len() as u64;
            return deps.iter().all(|&h| index.slot(h).is_some());
        }
        true
    }
}

impl SpanIndex {
    /// Capacity limits admitted placements, not memory reserved at launch.
    pub fn new(capacity: usize) -> Self {
        Self::with_watches(capacity, true)
    }
    pub(crate) fn with_watches(capacity: usize, watch_writes: bool) -> Self {
        // A slot can watch 15 byte runs and two mappings. All arena
        // indices are u32. The u16 byte offsets are local to one page.
        assert!(capacity > 0 && capacity <= (NONE as usize - 1) / (MAX_INSTRUCTION + 2));
        Self {
            slots: Vec::new(),
            code_owner: None,
            capacity,
            pinned: 0,
            free: NONE,
            physical: PhysicalIndex::default(),
            maps: BTreeMap::new(),
            pages: HashMap::new(),
            members: Arena::default(),
            overflow: Arena::default(),
            scratch: Vec::new(),
            logical_memberships: 0,
            write_generation: 0,
            watch_epoch: 0,
            code_epoch: 0,
            revision: 0,
            clock: Ring::new(),
            protected: Ring::new(),
            live: 0,
            watch_writes,
            work: InvalidationWork::default(),
        }
    }

    pub(crate) fn watches_frame(&self, frame: u32) -> bool {
        self.physical.watches_frame(frame)
    }
    /// Advances whenever a store may have to notify a new subscriber. A
    /// grant to store without this index is good for one value only.
    #[inline]
    pub(crate) fn watch_epoch(&self) -> u64 { self.watch_epoch }
    pub(crate) fn clear_placements(&mut self) {
        let watched = self.watch_epoch;
        let work = self.work;
        let epoch = self.code_epoch;
        let revision = self.revision;
        *self = Self::with_watches(self.capacity, self.watch_writes);
        self.code_epoch = epoch + UPPER_STEP + 1;
        self.revision = revision + 1;
        self.watch_epoch = watched + 1;
        self.work = work;
    }
    /// Retiring any placement ends the current run of stable handles.
    #[inline]
    pub(crate) fn revision(&self) -> u64 { self.revision }

    pub fn work(&self) -> InvalidationWork {
        self.work
    }
    #[inline]
    fn slot(&self, h: SpanHandle) -> Option<&Slot> {
        self.slots.get(h.slot as usize).filter(|s| s.live && s.generation == h.generation.get())
    }
    #[inline]
    pub fn get(&self, h: SpanHandle) -> Option<u32> {
        self.slot(h).map(|_| h.rule)
    }
    // Only execution hits set the reference bit. Planning and validity probes
    // may inspect a handle without changing the eviction order.
    #[inline]
    pub(crate) fn hit(&self, h: SpanHandle) -> Option<u32> {
        let s = self.slot(h)?;
        s.used.set(true);
        Some(h.rule)
    }
    /// No speculative fetch on a continuation. The same owner must have
    /// already renewed every page of this still-live placement.
    #[inline]
    pub(crate) fn fetched(&self, h: SpanHandle, epoch: u64, memory: &crate::mem::Memory) -> bool {
        let Some(slot) = self.slot(h) else { return false };
        if let Tracking::Page(_) = slot.tracking {
            return slot.epoch == epoch;
        }
        // One committed fetch covers one whole, unchanged page only.
        // A split needs the ordinary ordered refetch.
        let Tracking::Observed(r, mapping) = slot.tracking else { return false };
        let start = ByteSource { frame: r.frame, offset: r.start, mapping };
        slot.first == NONE && memory.fetched(epoch, slot.pc, start, r.end - r.start)
    }

    fn permits_runs(&self, deps: &[SpanHandle], memory: &Memory) -> bool {
        deps.iter().all(|&h| {
            self.runs(h, |a, s, n| memory.authorized_run(a, s, n)).is_some()
        })
    }

    /// Union of live generations and translations, ordered by first use.
    /// A shared slot certifies a whole page. Split instructions retain
    /// their own slot and contribute both page identities.
    pub(crate) fn permissions(&self, deps: &[SpanHandle], memory: &Memory) -> Option<Permissions> {
        if !memory.uniform_fetch_page() {
            return self.permits_runs(deps, memory).then_some(Permissions::Runs);
        }
        let mut seen = HashSet::new();
        let mut pages = Vec::with_capacity(1);
        let mut live = HashSet::new();
        let mut slots: Vec<SpanHandle> = Vec::with_capacity(1);
        for &h in deps {
            let key = (h.slot, h.generation);
            if slots.last().is_some_and(|x| x.shares_grant(h))
                || slots.first().is_some_and(|x| x.shares_grant(h)) || !slots.is_empty() && !live.insert(key) {
                continue;
            }
            slots.push(h);
            self.runs(h, |a, s, n| {
                let Some(page) = ExecutePage::of(a, s, n) else { return false };
                if pages.last() == Some(&page) || pages.first() == Some(&page)
                    || !pages.is_empty() && !seen.insert(page) {
                    return true;
                }
                pages.push(page);
                page.permitted(memory)
            })?;
        }
        Some(Permissions::Pages { pages, slots })
    }

    /// Retirement of any marked slot bumps code_epoch. Even on uniform
    /// memory a slot can be recycled without a mapping change.
    pub(crate) fn bind(&mut self, deps: &[SpanHandle], memory: &Memory) -> Option<Permissions> {
        let permissions = self.permissions(deps, memory)?;
        self.retain(permissions.receipts(deps));
        Some(permissions)
    }

    /// Publication after an asynchronous compilation must recheck both
    /// sets even if the mapping clock still matches the original one.
    pub(crate) fn publish(&mut self, deps: &[SpanHandle], memory: &Memory, proof: &Permissions) -> bool {
        if !proof.recheck(self, memory, deps, true, true, &mut 0) {
            return false;
        }
        self.retain(proof.receipts(deps));
        true
    }

    fn retain(&mut self, deps: &[SpanHandle]) {
        // Losing any member revokes the whole plan. Move its reusable
        // dependencies together only after all permissions have passed.
        let reused = deps.iter().any(|h| self.slots[h.slot as usize].used.get());
        for h in deps {
            let slot = &mut self.slots[h.slot as usize];
            slot.bound = true;
            if reused && !slot.retained && slot.next != NONE {
                slot.retained = true;
                self.clock.unlink(&mut self.slots, h.slot);
                self.protected.push(&mut self.slots, h.slot);
            }
        }
    }

    /// Changes whenever a bound placement retires. The high word changes
    /// only with upper-half ones, or when the low word is used up.
    pub(crate) fn code_epoch(&self) -> u64 {
        self.code_epoch
    }

    /// The part of an epoch that code in one half depends on: every link
    /// from the upper half stays there.
    pub(crate) fn epoch_for(epoch: u64, upper: bool) -> u64 {
        if upper { epoch & !(UPPER_STEP - 1) } else { epoch }
    }

    /// The public byte callback retains its original order and short circuit.
    pub fn authorize(&self, h: SpanHandle, mut check: impl FnMut(u64, ByteSource) -> bool) -> bool {
        self.runs(h, |pc, start, len| {
            crate::mem::check_bytes(pc, start, len, &mut check)
        }).is_some()
    }

    /// Recheck each actual contiguous run exactly once. Never combine
    /// distinct owners, pages or nonconsecutive offsets.
    pub(crate) fn runs(
        &self, h: SpanHandle, mut check: impl FnMut(u64, ByteSource, u16) -> bool,
    ) -> Option<u32> {
        let slot = self.slot(h)?;
        let mut next = slot.first;
        let mut offset = 0;
        let mut visit = |r: Interval, mapping| {
            let start = ByteSource { frame: r.frame, offset: r.start, mapping };
            let len = r.end - r.start;
            check(slot.pc.checked_add(offset)?, start, len).then_some(())?;
            offset += u64::from(len);
            Some(())
        };
        match slot.tracking {
            Tracking::Page(page) => {
                let pc = slot.pc.checked_add(u64::from(h.offset))?;
                return check(pc, page.source(h.offset), h.length).then_some(h.rule);
            }
            Tracking::Observed(r, m) => {
                visit(r, m)?;
                while next != NONE {
                    let (r, m, rest) = self.overflow[next];
                    visit(r, m)?;
                    next = rest;
                }
            }
            Tracking::Watched { .. } => {
                while next != NONE {
                    let link = &self.members[next];
                    if let Head::Physical(id, m) = link.head {
                        visit(self.physical.interval(id), m)?;
                    }
                    next = link.next_in_slot;
                }
            }
        }
        Some(h.rule)
    }

    /// Physical identity of an observed, page-local instruction. This
    /// identifies a candidate only. It grants no permission to execute it.
    pub(crate) fn page_source(&self, h: SpanHandle, pc: u64) -> Option<ByteSource> {
        let slot = self.slot(h)?;
        let Tracking::Page(page) = slot.tracking else { return None };
        (slot.pc.checked_add(u64::from(h.offset))? == pc).then(|| page.source(h.offset))
    }

    /// A uniform executable page lends a slot, never the rule identity.
    /// The caller supplies a separately decoded start on that same frame.
    pub(crate) fn on_page(
        &self, head: SpanHandle, pc: u64, at: u32, id: u32, length: u8,
    ) -> Option<SpanHandle> {
        let slot = self.slot(head)?;
        let Tracking::Page(page) = slot.tracking else { return None };
        let offset = (at as usize % PAGE) as u16;
        if slot.pc.checked_add(u64::from(offset))? != pc
            || page.source(offset).frame != at >> PAGE_SHIFT
            || usize::from(offset) + usize::from(length) > PAGE { return None; }
        Some(SpanHandle { rule: id, offset, length: length.into(), ..head })
    }

    pub(crate) fn place_image(&mut self, pc: u64, at: u32, id: u32, n: u8, epoch: u64) -> Option<SpanHandle> {
        if self.watch_writes { return None; }
        let first = ByteSource { frame: at >> PAGE_SHIFT, offset: (at as usize % PAGE) as u16, mapping: 0 };
        let page = ExecutePage::of(pc, first, n.into())?;
        self.place_page(pc, first, id, n.into(), page, epoch)
    }

    fn place_page(
        &mut self, pc: u64, first: ByteSource, rule: u32, length: u16, page: ExecutePage, epoch: u64,
    ) -> Option<SpanHandle> {
        let slot = if let Some(&id) = self.pages.get(&page) {
            id
        } else {
            let (id, _) = self.allocate(pc - u64::from(first.offset), false)?;
            self.slots[id as usize].tracking = Tracking::Page(page);
            self.pages.insert(page, id);
            id
        };
        let generation = NonZeroU32::new(self.slots[slot as usize].generation)?;
        self.slots[slot as usize].epoch = epoch;
        Some(SpanHandle { slot, generation, rule, offset: first.offset, length })
    }

    /// Publish only the start actually decoded. Uniform fetches on the
    /// same translation share a single receipt, independent of visit order.
    pub(crate) fn place(
        &mut self, pc: u64, resolved: &crate::exec::rules::Resolved, epoch: u64, memory: &Memory,
    ) -> Option<SpanHandle> {
        let first = resolved.sources[0];
        let length = u16::from(resolved.length);
        let h = if !self.watch_writes && resolved.contiguous && memory.uniform_fetch_page()
            && let Some(page) = ExecutePage::of(pc, first, length)
        {
            return self.place_page(pc, first, resolved.id, length, page, epoch);
        } else {
            self.insert_fast(pc, resolved)?
        };
        self.slots[h.slot as usize].epoch = epoch;
        Some(h)
    }

    #[inline]
    pub(crate) fn placed(&self, h: SpanHandle, epoch: u64, memory: &Memory) -> Option<u32> {
        (self.slot(h)?.epoch == epoch || self.fetched(h, epoch, memory)).then_some(h.rule)
    }

    /// No executable translation of the paged owner covers `pc` now, so no
    /// execution can observe its bytes until a later mapping refetches them.
    pub(crate) fn absent(memory: &Memory, pc: u64) -> bool {
        memory.has_word_pages() && memory.check(pc, 1, crate::mem::EXECUTE).is_err()
    }

    pub(crate) fn refresh(&mut self, h: SpanHandle, epoch: u64, memory: &mut Memory) -> Option<u32> {
        let slot = self.slot(h)?;
        if slot.epoch == epoch {
            slot.used.set(true);
            return Some(h.rule);
        }
        if self.runs(h, |a, s, n| memory.refetch(epoch, a, s, n)).is_none() {
            // Nothing executes at an untranslated address. Keep the slot:
            // a new process demand-faults the same shared text again, and
            // the next refresh compares the bytes once they are mapped.
            if !Self::absent(memory, self.slots[h.slot as usize].pc + u64::from(h.offset)) { self.invalidate(h); }
            return None;
        }
        self.slots[h.slot as usize].epoch = epoch;
        Some(h.rule)
    }

    /// Only bytes consumed from the first authorized prefix are contiguous.
    /// A second prefix always requires checking the original sources.
    pub(crate) fn insert_fast(&mut self, pc: u64, resolved: &crate::exec::rules::Resolved) -> Option<SpanHandle> {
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
    pub(crate) fn code_owner(&mut self) -> CodeIndexOwner {
        CodeIndexOwner(std::rc::Rc::downgrade(self.code_owner.get_or_insert_with(|| std::rc::Rc::new(()))))
    }

    /// One generation receipt for a source page. Physical frame writes
    /// revoke it even through an alias; mapping changes revoke it even if
    /// the new mapping contains identical bytes. No per-byte memberships.
    pub(crate) fn insert_code_page(&mut self, pc: u64, first: ByteSource) -> Option<SpanHandle> {
        // A published cut needs durable authority. Reserve one slot for
        // ordinary placement progress, and never evict to acquire a lease.
        if !self.watch_writes || self.pinned >= self.capacity - 1 || self.free == NONE && self.slots.len() == self.capacity {
            return None;
        }
        let (id, generation) = self.allocate(pc, true)?;
        self.subscribe_map(id, first.mapping);
        self.subscribe(id, Head::CodeFrame(first.frame));
        self.logical_memberships += 1;
        Some(SpanHandle::exact(id, generation, u32::MAX))
    }

    #[inline]
    fn insert_contiguous(&mut self, pc: u64, rule: u32, first: ByteSource, len: u8) -> Option<SpanHandle> {
        let (id, generation) = self.allocate(pc, false)?;
        self.subscribe_map(id, first.mapping);
        self.subscribe_run(id, first, u16::from(len));
        Some(SpanHandle::exact(id, generation, rule))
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
        let (id, generation) = self.allocate(pc, false)?;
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
            self.subscribe_run(id, a, (end - start) as u16);
            end = start;
        }
        Some(SpanHandle::exact(id, generation, rule))
    }
    fn subscribe_run(&mut self, id: Id, start: ByteSource, len: u16) {
        let range = Interval { frame: start.frame, start: start.offset, end: start.offset + len };
        if self.watch_writes {
            self.watch_epoch += u64::from(!self.physical.watches_frame(range.frame));
            let class = self.physical.intern(range);
            self.subscribe(id, Head::Physical(class, start.mapping));
        } else {
            let slot = &mut self.slots[id as usize];
            if let Tracking::Observed(r, m) = slot.tracking {
                slot.first = self.overflow.add((r, m, slot.first));
            }
            slot.tracking = Tracking::Observed(range, start.mapping);
        }
        self.logical_memberships += usize::from(len);
    }

    fn subscribe_map(&mut self, id: Id, m: u32) {
        if !self.watch_writes {
            return;
        }
        self.subscribe(id, Head::Mapping(m));
        self.logical_memberships += 1;
    }

    fn allocate(&mut self, pc: u64, pinned: bool) -> Option<(Id, NonZeroU32)> {
        if self.free == NONE && self.slots.len() == self.capacity {
            self.evict_slot()?;
        }
        let (id, generation) = if self.free == NONE {
            (self.slots.len() as Id, 1)
        } else {
            let id = self.free;
            let s = &self.slots[id as usize];
            self.free = s.first;
            (id, s.generation + 1)
        };
        let s = Slot {
            generation, live: true, pinned, bound: false, used: Cell::new(false),
            retained: false, previous: NONE, next: NONE, tracking: Tracking::Watched { marked: 0 }, epoch: 0, pc, first: NONE,
        };
        if id as usize == self.slots.len() {
            if self.slots.len() == self.slots.capacity() {
                self.grow_placement_buffers();
            }
            self.slots.push(s);
        } else {
            self.slots[id as usize] = s;
        }
        if pinned {
            self.pinned += 1;
        } else if generation != u32::MAX {
            self.clock.push(&mut self.slots, id);
        }
        self.live += 1;
        // Generations start at one and the final generation is never
        // recycled. Zero can represent an absent placement in the index.
        Some((id, NonZeroU32::new(generation).unwrap()))
    }

    pub(crate) fn reserve_starts(&mut self, count: usize) {
        let count = count.min(self.capacity);
        if !self.watch_writes || count <= self.slots.capacity() { return; }
        // A write must remain allocation-free even if a later reservation
        // fails. Cover every new slot before expanding the slot array.
        if self.scratch.try_reserve_exact(count - self.scratch.len()).is_err()
            || self.slots.try_reserve_exact(count - self.slots.len()).is_err()
        {
            return;
        }
        // Also cover any excess capacity returned by the allocator.
        self.reserve_scratch();
        // A contiguous instruction usually has one mapping and one interval.
        self.members.reserve_total(count * 2);
        self.physical.reserve_intervals(count);
    }

    #[cold]
    #[inline(never)]
    fn grow_placement_buffers(&mut self) {
        // A hint need not be a power of two. A final doubling past the
        // placement limit would allocate slots we could never issue.
        let len = self.slots.len();
        if 2 * len > self.capacity {
            self.slots.reserve_exact(self.capacity - len);
        } else {
            self.slots.reserve(1);
        }
        self.reserve_scratch();
    }

    fn reserve_scratch(&mut self) {
        let limit = self.slots.capacity().min(self.capacity);
        // A write can collect every created slot once. Provision that
        // worklist before publishing any newly admitted placements.
        if self.watch_writes {
            self.scratch.reserve_exact(limit - self.scratch.len());
        }
    }

    /// At capacity, the larger ring supplies a victim. A stream of cold
    /// starts cannot flush a reused plan. New plans still displace old
    /// ones in FIFO order. Only ordinary entries spend second chances.
    fn evict_slot(&mut self) -> Option<()> {
        let victim = if self.protected.len > self.clock.len {
            self.protected.head
        } else {
            if self.clock.head == NONE { return None; }
            for _ in 0..4 {
                let slot = &self.slots[self.clock.head as usize];
                if !slot.used.replace(false) { break; }
                self.clock.head = slot.next;
            }
            self.clock.head
        };
        self.remove(victim, true);
        Some(())
    }

    fn head(&self, h: Head) -> Id {
        match h {
            Head::Physical(class, _) => self.physical.head(class),
            Head::CodeFrame(frame) => self.physical.code_head(frame),
            Head::Mapping(m) => self.maps.get(&m).copied().unwrap_or(NONE),
        }
    }
    fn set_head(&mut self, h: Head, id: Id) {
        match h {
            Head::Physical(class, _) => self.physical.set_head(class, id),
            Head::CodeFrame(frame) => self.physical.set_code_head(frame, id),
            Head::Mapping(m) => {
                if id == NONE {
                    self.maps.remove(&m);
                } else {
                    self.maps.insert(m, id);
                }
            }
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
        self.revision += 1;
        let s = &self.slots[slot as usize];
        if s.next != NONE {
            let ring = if s.retained { &mut self.protected } else { &mut self.clock };
            ring.unlink(&mut self.slots, slot);
        }
        self.live -= 1;
        let record = &self.slots[slot as usize];
        let mut id = record.first;
        if let Tracking::Page(page) = record.tracking {
            self.pages.remove(&page);
        } else if let Tracking::Observed(r, _) = record.tracking {
            self.logical_memberships -= usize::from(r.end - r.start);
            while id != NONE {
                let (r, _, rest) = self.overflow.take(id);
                self.logical_memberships -= usize::from(r.end - r.start);
                id = rest;
            }
        } else {
            self.unsubscribe(id);
        }
        let s = &mut self.slots[slot as usize];
        if s.pinned {
            debug_assert!(!eviction);
            s.pinned = false;
            self.pinned -= 1;
        }
        if s.bound {
            self.code_epoch += if s.pc >= crate::mem::UPPER_HALF { UPPER_STEP + 1 } else { 1 };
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
    fn unsubscribe(&mut self, mut id: Id) {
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
            self.logical_memberships -= match link.head {
                Head::Physical(class, _) => {
                    let r = self.physical.interval(class);
                    self.physical.release_if_empty(class);
                    usize::from(r.end - r.start)
                }
                _ => 1,
            };
            id = link.next_in_slot;
        }
    }
    fn begin(&mut self) {
        self.scratch.clear();
        // Class and placement stamps share one epoch. Clear both on wrap so a
        // recycled epoch cannot suppress a real dependency.
        if self.write_generation == u64::MAX {
            for s in &mut self.slots {
                if let Tracking::Watched { marked } = &mut s.tracking {
                    *marked = 0;
                }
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
            let Tracking::Watched { marked } = &mut slot.tracking else { unreachable!() };
            if *marked != epoch {
                *marked = epoch;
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
    /// The mapping supplied consecutive physical frame identities.
    /// Pay skipped byte epochs together. Re-seek after each notification
    /// because a single invalidation may remove later subscriptions too.
    pub(crate) fn write_run(&mut self, source: ByteSource, length: usize) {
        if length <= PAGE - usize::from(source.offset) {
            if !self.advance_if_unwatched_frame(source.frame, length as u16) {
                self.write(source.frame, source.offset, length);
            }
            return;
        }
        let mut at = (u64::from(source.frame) << PAGE_SHIFT) + u64::from(source.offset);
        let end = at + length as u64;
        while at < end {
            let Some(frame) = self.physical.next_watched((at >> PAGE_SHIFT) as u32) else { break };
            let base = u64::from(frame) << PAGE_SHIFT;
            if base >= end { break; }
            self.advance_unobserved_writes(base.saturating_sub(at));
            let begin = at.max(base);
            at = end.min(base + PAGE as u64);
            self.write(frame, (begin - base) as u16, (at - begin) as usize);
        }
        self.advance_unobserved_writes(end - at);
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
    pub(crate) fn has_mapping_watches(&self) -> bool { !self.maps.is_empty() }

    // The owner allocates increasing IDs within one backing run. Only
    // subscribed IDs require a walk. A split placement can unsubscribe
    // the next mapping, so resume the ordered search after each removal.
    pub(crate) fn remap_run(&mut self, first: u32, len: u32) {
        if len == 0 { return; }
        let last = first + (len - 1);
        let mut at = first;
        while let Some((&id, _)) = self.maps.range(at..=last).next() {
            self.advance_unobserved_writes(u64::from(id - at));
            self.remap(id);
            if id == last { return; }
            at = id + 1;
        }
        self.advance_unobserved_writes(u64::from(last - at) + 1);
    }

    pub fn remap(&mut self, mapping: u32) {
        self.begin();
        let head = self.head(Head::Mapping(mapping));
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
        self.live
    }
    /// Logical source bytes and reverse mapping subscriptions.
    pub fn subscriptions(&self) -> usize {
        self.logical_memberships
    }
    pub fn invalidate(&mut self, h: SpanHandle) {
        if self.get(h).is_some() {
            self.remove(h.slot, false);
        }
    }
    pub fn pc(&self, h: SpanHandle) -> Option<u64> {
        self.slot(h).map(|s| s.pc + u64::from(h.offset))
    }
}

/// A zero-based ID into a bounded arena. One-based storage leaves
/// zero for an empty byte offset, so 4096 slots fit in 16 KiB.
pub(crate) struct IdImage(RelImage<NonZeroU32>);

impl IdImage {
    pub(crate) fn new(length: u32) -> Self { Self(RelImage::new_adaptive(length)) }
    pub(crate) fn extent(&self) -> u32 { self.0.extent() }
    pub(crate) fn recycle(&mut self) { self.0.recycle(); }
    pub(crate) fn contains_offset(&self, k: u32) -> bool { self.0.contains_offset(k) }
    #[inline(always)]
    pub(crate) fn get(&self, k: u32) -> Option<u32> {
        self.0.get(k).map(|id| id.get() - 1)
    }
    pub(crate) fn set(&mut self, k: u32, value: u32) -> bool {
        let Some(id) = NonZeroU32::new(value.wrapping_add(1)) else { return false };
        self.0.set(k, id)
    }
}

/// Stay inline through sixteen starts. Beyond that, split the 32-bit
/// offset into 10/14/8 bits. Replacing a window then drops only the
/// populated directories, even when the caller spans all four GiB.
const REL_INLINE: usize = 16;
// A directory still covers 4 MiB. Map each occupied 256-byte range to
// a dense leaf. Sixteen leaves share an allocation, even for distant PCs.
const LEAF: usize = 256;
const DIRECTORY: usize = (1 << 22) / LEAF;
type Table<T> = Box<[Option<T>]>;

pub struct RelImage<T: Copy> {
    length: u32,
    inline_len: usize,
    inline_keys: [u32; REL_INLINE],
    inline_vals: [Option<T>; REL_INLINE],
    pages: Vec<Option<Table<NonZeroU32>>>,
    spare: Vec<Table<NonZeroU32>>,
    storage: Vec<Table<T>>,
    used: usize,
}

impl<T: Copy> RelImage<T> {
    pub(crate) fn extent(&self) -> u32 { self.length }

    pub fn new(length: u32) -> Self {
        let mut image = Self::new_adaptive(length);
        image.allocate_root();
        image
    }

    pub(crate) fn new_adaptive(length: u32) -> Self {
        Self {
            length,
            inline_len: 0,
            inline_keys: [0; REL_INLINE],
            inline_vals: [None; REL_INLINE],
            pages: Vec::new(),
            spare: Vec::new(),
            storage: Vec::new(),
            used: 0,
        }
    }

    // Keep storage across address windows. Detaching the directory
    // makes every old key unreachable. Clear on reuse only.
    pub(crate) fn recycle(&mut self) {
        self.inline_len = 0;
        self.spare.extend(self.pages.drain(..).flatten());
        self.used = 0;
    }

    fn allocate_root(&mut self) {
        self.pages.resize_with((self.length as usize).div_ceil(DIRECTORY * LEAF), || None);
    }

    pub(crate) fn contains_offset(&self, k: u32) -> bool { k < self.length }

    #[inline(never)]
    fn find(&self, k: u32) -> Option<usize> {
        self.inline_keys[..self.inline_len].iter().position(|&key| key == k)
    }

    #[inline(always)]
    pub fn get(&self, k: u32) -> Option<T> {
        if !self.contains_offset(k) { return None; }
        if self.pages.is_empty() {
            return self.inline_vals[self.find(k)?];
        }
        let k = k as usize;
        let dir = self.pages[k / (DIRECTORY * LEAF)].as_ref()?;
        let leaf = dir[k / LEAF % DIRECTORY]?.get() as usize - 1;
        let at = leaf * LEAF + k % LEAF;
        self.storage[at / PAGE][at % PAGE]
    }

    #[inline(never)]
    pub fn set(&mut self, k: u32, value: T) -> bool {
        if !self.contains_offset(k) { return false; }
        if self.pages.is_empty() {
            let i = self.find(k).unwrap_or(self.inline_len);
            if i < REL_INLINE {
                self.inline_len = self.inline_len.max(i + 1);
                self.inline_keys[i] = k;
                self.inline_vals[i] = Some(value);
                return true;
            }
            self.allocate_root();
            for i in 0..REL_INLINE {
                self.put(self.inline_keys[i] as usize, self.inline_vals[i].unwrap());
            }
        }
        self.put(k as usize, value);
        true
    }

    #[cold]
    fn put(&mut self, k: usize, value: T) {
        let dir = self.pages[k / (DIRECTORY * LEAF)].get_or_insert_with(|| {
            let remaining = (self.length as usize).div_ceil(LEAF) - k / (DIRECTORY * LEAF) * DIRECTORY;
            let size = remaining.min(DIRECTORY);
            if let Some(mut dir) = self.spare.pop() && dir.len() == size {
                dir.fill(None);
                return dir;
            }
            vec![None; size].into_boxed_slice()
        });
        let slot = &mut dir[k / LEAF % DIRECTORY];
        let start = if let Some(id) = *slot {
            (id.get() as usize - 1) * LEAF
        } else {
            let start = self.used * LEAF;
            if start / PAGE == self.storage.len() {
                self.storage.push(vec![None; PAGE].into_boxed_slice());
            } else if start % PAGE == 0 {
                self.storage[start / PAGE].fill(None);
            }
            *slot = NonZeroU32::new((start / LEAF + 1) as u32);
            self.used += 1;
            start
        };
        let at = start + k % LEAF;
        self.storage[at / PAGE][at % PAGE] = Some(value);
    }

    /// Count populated 4 KiB address ranges, independent of the physical leaf size.
    pub fn allocated_pages(&self) -> usize {
        self.pages.iter().flatten()
            .map(|dir| dir.chunks(PAGE / LEAF).filter(|range| range.iter().any(Option::is_some)).count())
            .sum()
    }
}

#[cfg(test)]
#[path = "../../../test/unit/mem/index/adaptive.rs"]
mod adaptive_tests;

#[cfg(test)]
#[path = "../../../test/unit/mem/index.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../test/unit/mem/index/physical.rs"]
mod physical_tests;


#[cfg(test)]
#[path = "../../../test/unit/mem/index/unobserved_file_frame.rs"]
mod unobserved_file_frame_tests;
