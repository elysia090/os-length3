//! Guest-owned pages. Every decoded placement subscribes to physical bytes and
//! mapping identity; writes and remaps revoke both before further execution.
use crate::cache::{ByteSource, SpanIndex};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod byte_stream;
mod backing;
mod initial_extent;
mod page_table;
use backing::{Allocation, Backing};
use initial_extent::{InitialExtent, RetiredPages};
mod repeated;
#[cfg(any(target_arch = "wasm32", test))]
mod ticket;
use page_table::PageTable;
pub const PAGE: usize = 4096;
pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
pub use crate::fetch::{EXECUTE, Fault};

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) enum CommittedWrite {
    UnchangedDependencies,
    RevokedDependencies,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHandle {
    slot: u32,
    generation: u32,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameWork {
    pub allocated_zeroed: u64,
    pub cleared: u64,
    pub copied: u64,
}
/// A logical reservation is distinct from its physical allocation and from the
/// permissions of each page. ELF intervals sharing a page keep separate IDs.
pub(crate) struct LogicalRange {
    id: u64,
    start: u64,
    end: Cell<u64>,
}
/// Only the process heap retains a growable reservation. Its backing can move,
/// while page lookups always obtain the current base through one shared cell.
pub(crate) struct AnonymousRegion {
    range: Rc<LogicalRange>,
    allocation: usize,
    length: u64,
}
struct Frame {
    allocation: usize,
    offset: usize,
    generation: u32,
    aliases: u32,
    live: bool,
}
#[derive(Clone)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct Mapping {
    frame: FrameHandle,
    permissions: u8,
    id: u32,
    base: Rc<Backing>,
    offset: usize,
    allocation: usize,
    ranges: Vec<Rc<LogicalRange>>,
}
/// A borrowed authority result, whether its row is explicit or derived.
struct MappingView<'a> {
    frame: FrameHandle,
    permissions: u8,
    id: u32,
    base: &'a Backing,
    offset: usize,
    allocation: usize,
    ranges: &'a [Rc<LogicalRange>],
}

impl Mapping {
    fn view(&self) -> MappingView<'_> {
        MappingView {
            frame: self.frame,
            permissions: self.permissions,
            id: self.id,
            base: &self.base,
            offset: self.offset,
            allocation: self.allocation,
            ranges: &self.ranges,
        }
    }
}
#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct ResolvedSpan {
    pointer: usize,
    source: ByteSource,
    last: Option<ByteSource>,
}
/// A cold syscall's checked operand, not a saved or transferable authority.
/// Callers consume it while the same Memory borrow excludes mapping changes.
struct SyscallSpan {
    sources: [ByteSource; 2],
    first_length: usize,
    length: usize,
}
#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct LookupRequest {
    address: u64,
    length: usize,
    access: u8,
    resolved: Option<ResolvedSpan>,
}
#[derive(Clone, Default)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) struct AddressView {
    maps: Weak<RefCell<PageTable>>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    lookups: Rc<Cell<Option<LookupRequest>>>,
}
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
impl AddressView {
    /// Resolves exactly one full-width operand. An active lookup records this
    /// authority result so execution consumes it without a second map walk.
    fn span(&self, address: u64, length: u64, access: u8) -> Option<ResolvedSpan> {
        let end = address.checked_add(length)?;
        if length == 0 {
            return None;
        }
        if let Some(r) = self.lookups.get() {
            if r.address != address
                || r.length as u64 != length
                || r.access != access
                || r.resolved.is_some()
            {
                return None;
            }
        }
        let maps = self.maps.upgrade()?;
        let maps = maps.borrow();
        let m = maps.view(address >> 12)?;
        if m.permissions & access != access {
            return None;
        }
        // The list is local to this page (one entry for ordinary anonymous
        // mappings, at most the admitted ELF segment count for shared pages).
        // No operand enumerates the process's other logical reservations.
        let range = m
            .ranges
            .iter()
            .find(|r| r.start <= address && end <= r.end.get())?;
        let mut last = None;
        let offset = m.offset.checked_add((address & 4095) as usize)?;
        let pointer = m.base.address().checked_add(offset)?;
        let mut page = (address & !4095).checked_add(PAGE as u64)?;
        while page < end {
            let next = maps.view(page >> 12)?;
            if next.permissions & access != access
                || next.allocation != m.allocation
                || !next.ranges.iter().any(|r| r.id == range.id)
                || next.base.address().checked_add(next.offset)?
                    != pointer.checked_add(usize::try_from(page - address).ok()?)?
            {
                return None;
            }
            last = Some(ByteSource {
                frame: next.frame.slot,
                offset: 0,
                mapping: next.id,
            });
            page = page.checked_add(PAGE as u64)?;
        }
        // Resolve all authorities before exposing raw storage. The backing
        // stays materialized, so a retained address can never be zero-elided.
        m.base.materialize(offset.checked_add(usize::try_from(length).ok()?)?);
        let span = ResolvedSpan {
            pointer,
            source: ByteSource {
                frame: m.frame.slot,
                offset: (address & 4095) as u16,
                mapping: m.id,
            },
            last,
        };
        if let Some(mut r) = self.lookups.get() {
            r.resolved = Some(span);
            self.lookups.set(Some(r));
        }
        Some(span)
    }
    pub(crate) fn resolve(&self, address: u64, length: u64, access: u8) -> Option<usize> {
        self.span(address, length, access).map(|span| span.pointer)
    }
}
/// An external OS owns data and immutable execute grants. Callbacks transport
/// only requested bytes; permission probes have no materialization side effect.
pub trait ExternalMemory {
    fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault>;
    fn read(&self, address: u64, bytes: &mut [u8]) -> Result<(), Fault>;
    fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault>;
    fn permits(&self, address: u64, length: usize, access: u8) -> bool;
    fn epoch(&self) -> u64;
    fn authorized(&self, address: u64, source: ByteSource) -> bool;
}
#[derive(Clone, Copy)]
struct ReadableWordPage {
    guest_page: u64,
    frame_slot: u32,
}

/// The page-table allocation is an owner identity even if Memory is moved.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct CodeOwner(Weak<RefCell<PageTable>>);

#[cfg(any(target_arch = "wasm32", test))]
impl CodeOwner {
    pub(crate) fn matches(&self, memory: &Memory) -> bool {
        self.0.as_ptr() == Rc::as_ptr(&memory.maps)
    }
}

#[derive(Default)]
pub struct Memory {
    frames: Vec<Frame>,
    allocations: Vec<Allocation>,
    free_allocations: BTreeMap<usize, Vec<usize>>,
    next_range: u64,
    free: Vec<u32>,
    maps: Rc<RefCell<PageTable>>,
    word_read_page: Cell<Option<ReadableWordPage>>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    lookups: Rc<Cell<Option<LookupRequest>>>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    lookup_slot: Option<u32>,
    next_mapping: u32,
    frame_work: FrameWork,
    external: Option<Box<dyn ExternalMemory>>,
}
impl Memory {
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn code_owner(&self) -> CodeOwner {
        CodeOwner(Rc::downgrade(&self.maps))
    }

    pub fn external(source: Box<dyn ExternalMemory>) -> Self {
        Self {
            external: Some(source),
            ..Self::default()
        }
    }
    // Only the resident single-owner RAM has unobservable reads. A connected
    // address hook or an external reader can observe even repeated equal EAs.
    pub(crate) fn local_read_scope(&self) -> bool {
        self.external.is_none() && self.lookup_slot.is_none()
    }
    pub fn is_external(&self) -> bool {
        self.external.is_some()
    }
    pub fn code_epoch(&self) -> u64 {
        self.external.as_ref().map_or(0, |m| m.epoch())
    }
    pub fn authorized(&self, address: u64, source: ByteSource) -> bool {
        self.external
            .as_ref()
            .is_none_or(|m| m.authorized(address, source))
    }
    pub fn check(&self, address: u64, length: usize, access: u8) -> Result<(), Fault> {
        if length == 0 {
            return Ok(());
        }
        if let Some(m) = &self.external {
            if address.checked_add(length as u64 - 1).is_some()
                && m.permits(address, length, access)
            {
                return Ok(());
            }
            return Err(Fault {
                address,
                access,
                present: false,
            });
        }
        for i in 0..length {
            let at = address.checked_add(i as u64).ok_or(Fault {
                address,
                access,
                present: false,
            })?;
            self.source(at, access)?;
        }
        Ok(())
    }

    fn frame_bytes(&self, slot: u32) -> &[u8] {
        let frame = &self.frames[slot as usize];
        &self.allocations[frame.allocation].read(frame.offset + PAGE)[frame.offset..]
    }
    fn frame_bytes_mut(&mut self, slot: u32) -> &mut [u8] {
        let frame = &self.frames[slot as usize];
        &mut self.allocations[frame.allocation].write(frame.offset + PAGE)[frame.offset..]
    }
    /// Reuse a fully unreferenced run, indexed by size, or allocate only the
    /// requested mapped pages. A growable heap reservation is never in this pool.
    fn allocation(&mut self, bytes: usize) -> usize {
        self.lookups.set(None);
        let size = self
            .free_allocations
            .range(bytes..)
            .next()
            .or_else(|| self.free_allocations.last_key_value())
            .map(|(&n, _)| n);
        if let Some(size) = size {
            let pool = self.free_allocations.get_mut(&size).unwrap();
            let id = pool.pop().unwrap();
            if pool.is_empty() {
                self.free_allocations.remove(&size);
            }
            let allocation = &mut self.allocations[id];
            debug_assert_eq!(allocation.live_frames, 0);
            debug_assert!(!allocation.reserved);
            let previous = allocation.len();
            allocation.reuse(bytes);
            self.frame_work.allocated_zeroed += bytes.saturating_sub(previous) as u64;
            self.frame_work.cleared += bytes.min(previous) as u64;
            return id;
        }
        self.fresh_allocation(bytes, false)
    }

    fn fresh_allocation(&mut self, bytes: usize, deferred: bool) -> usize {
        self.frame_work.allocated_zeroed += bytes as u64;
        let id = self.allocations.len();
        self.allocations.push(Allocation::new(bytes, deferred));
        id
    }

    /// Reserve all contiguous storage before the first frame becomes visible.
    /// A final zero-fill segment need not touch its unobserved suffix.
    pub(crate) fn new_load_run(&mut self, count: usize, deferred: bool) -> Vec<FrameHandle> {
        let bytes = count.checked_mul(PAGE).expect("load capacity");
        let allocation = if self.free_allocations.is_empty() {
            self.fresh_allocation(bytes, deferred)
        } else {
            debug_assert!(!deferred);
            self.allocation(bytes)
        };
        self.frames.reserve(count.saturating_sub(self.free.len()));
        (0..count).map(|page| self.frame(allocation, page * PAGE)).collect()
    }
    fn frame(&mut self, allocation: usize, offset: usize) -> FrameHandle {
        let slot = if let Some(slot) = self.free.pop() {
            let old = &self.frames[slot as usize];
            debug_assert!(!old.live && old.aliases == 0 && old.generation < u32::MAX);
            let generation = old.generation + 1;
            self.frames[slot as usize] = Frame {
                allocation,
                offset,
                generation,
                aliases: 0,
                live: true,
            };
            slot
        } else {
            let slot = u32::try_from(self.frames.len()).expect("frame capacity");
            self.frames.push(Frame {
                allocation,
                offset,
                generation: 1,
                aliases: 0,
                live: true,
            });
            slot
        };
        self.allocations[allocation].live_frames += 1;
        FrameHandle {
            slot,
            generation: self.frames[slot as usize].generation,
        }
    }
    /// Consecutive mapped pages have genuinely contiguous ownership. Individual
    /// frame identities remain separate for aliases, leases and invalidation.
    pub(crate) fn new_frame_run(&mut self, pages: &[&[u8]]) -> Vec<FrameHandle> {
        assert!(pages.iter().all(|p| p.len() <= PAGE));
        if pages.is_empty() {
            return Vec::new();
        }
        let count = u32::try_from(pages.len()).expect("frame capacity");
        u32::try_from(self.frames.len())
            .ok()
            .and_then(|first| first.checked_add(count.saturating_sub(self.free.len() as u32)))
            .expect("frame capacity");
        let bytes = pages.len().checked_mul(PAGE).expect("frame capacity");
        let allocation = self.allocation(bytes);
        let mut result = Vec::with_capacity(pages.len());
        for (i, data) in pages.iter().enumerate() {
            let frame = self.frame(allocation, i * PAGE);
            self.frame_bytes_mut(frame.slot)[..data.len()].copy_from_slice(data);
            self.frame_work.copied += data.len() as u64;
            result.push(frame);
        }
        result
    }
    #[inline(never)]
    pub(crate) fn install_stack(
        &mut self,
        base: u64,
        pages: u32,
        index: &mut SpanIndex,
        initialize: Option<&dyn Fn(&mut [u8])>,
    ) -> Result<(), &'static str> {
        let pages = pages as usize;
        if pages == 0 {
            return Ok(());
        }
        let length = pages.checked_mul(PAGE).ok_or("frame capacity")?;
        u32::try_from(self.frames.len()).ok()
            .and_then(|n| n.checked_add((pages as u32).saturating_sub(self.free.len() as u32)))
            .ok_or("frame capacity")?;
        // Reserve and initialize the final backing before minting a frame.
        // Mint all the new frames before any old mapping can be replaced.
        let end = base.checked_add(length as u64).ok_or("invalid mapping")?;
        if base & (PAGE as u64 - 1) != 0 {
            return Err("invalid mapping");
        }
        let pristine = self.free.is_empty()
            && self.free_allocations.is_empty()
            && !self.maps.borrow().overlaps(base >> 12, end >> 12);
        let allocation = if pristine {
            self.fresh_allocation(length, false)
        } else {
            self.allocation(length)
        };
        if let Some(initialize) = initialize {
            initialize(self.allocations[allocation].write(length));
        }
        let frames: Vec<_> = (0..pages).map(|i| self.frame(allocation, i * PAGE)).collect();
        let range = self.logical_range(base, end);
        self.install_load_extent(base >> 12, &frames, READ | WRITE, &[range], index, pristine)
    }
    pub(crate) fn logical_range(&mut self, base: u64, end: u64) -> Rc<LogicalRange> {
        let id = self.next_range;
        self.next_range = self
            .next_range
            .checked_add(1)
            .expect("logical mapping capacity");
        Rc::new(LogicalRange {
            id,
            start: base,
            end: Cell::new(end),
        })
    }
    #[cfg(test)]
    pub(crate) fn address_range(&mut self, base: u64, length: u64) {
        if let Some(end) = base.checked_add(length) {
            if length == 0 {
                return;
            }
            let range = self.logical_range(base, end);
            self.maps.borrow_mut().register_range(base, end, range);
            self.lookups.set(None);
        }
    }
    pub fn new_frame(&mut self, data: &[u8]) -> FrameHandle {
        self.new_frame_run(&[data])[0]
    }
    fn mapping_capacity(&self, base: u64, length: u64) -> bool {
        if base & 4095 != 0
            || length == 0
            || length & 4095 != 0
            || base.checked_add(length).is_none()
        {
            return false;
        }
        let pages = length / PAGE as u64;
        let extra_frames = pages.saturating_sub(self.free.len() as u64);
        pages <= u32::MAX as u64
            && (self.frames.len() as u64)
                .checked_add(extra_frames)
                .is_some_and(|n| n <= u32::MAX as u64)
            && (self.next_mapping as u64)
                .checked_add(pages)
                .is_some_and(|n| n <= u32::MAX as u64)
            && self.next_range != u64::MAX
            && usize::try_from(length).is_ok()
    }
    /// Install one new anonymous reservation. Replacing an old page removes its
    /// old logical membership as well as its execute subscriptions.
    pub(crate) fn anonymous(
        &mut self,
        base: u64,
        length: u64,
        permissions: u8,
        growable: bool,
        index: &mut SpanIndex,
    ) -> Result<AnonymousRegion, ()> {
        if permissions & !7 != 0 || !self.mapping_capacity(base, length) {
            return Err(());
        }
        let range = self.logical_range(base, base + length);
        let single;
        let many;
        let frames: &[FrameHandle] = if length == PAGE as u64 {
            let allocation = self.allocation(PAGE);
            single = [self.frame(allocation, 0)];
            &single
        } else {
            many = self.new_frame_run(&vec![&[][..]; (length / PAGE as u64) as usize]);
            &many
        };
        let allocation = self.frames[frames[0].slot as usize].allocation;
        self.allocations[allocation].reserved = growable;
        for (i, &frame) in frames.iter().enumerate() {
            let address = base + i as u64 * PAGE as u64;
            self.map(address, frame, permissions, index)
                .map_err(|_| ())?;
            self.maps
                .borrow_mut()
                .get_mut(&(address >> 12))
                .unwrap()
                .ranges
                .push(range.clone());
        }
        Ok(AnonymousRegion {
            range,
            allocation,
            length,
        })
    }
    /// Change only the heap's admitted end. Vec growth is amortized; relocating
    /// backing updates one shared base cell, not every page or compiled region.
    /// No raw backing address is retained by generated code: its memory imports
    /// resolve each operand through this same map. Outstanding lookup receipts
    /// are revoked before any storage change.
    pub(crate) fn resize_anonymous(
        &mut self,
        region: &mut AnonymousRegion,
        length: u64,
        index: &mut SpanIndex,
    ) -> Result<(), ()> {
        let base = region.range.start;
        if length & 4095 != 0 || base.checked_add(length).is_none() {
            return Err(());
        }
        if length > region.length {
            let growth = length - region.length;
            let start = base + region.length;
            if !self.mapping_capacity(start, growth)
                || self
                    .maps
                    .borrow()
                    .overlaps(start >> 12,(base + length) >> 12)
            {
                return Err(());
            }
            let new_length = usize::try_from(length).map_err(|_| ())?;
            self.lookups.set(None);
            let allocation = &mut self.allocations[region.allocation];
            debug_assert!(allocation.reserved);
            let old_storage = allocation.len();
            if new_length > old_storage {
                // Invalidate the published base before reallocating, then
                // publish its successor only after new bytes are initialized.
                allocation.grow(new_length);
                self.frame_work.allocated_zeroed += (new_length - old_storage) as u64;
            }
            let cleared_end = new_length.min(old_storage);
            allocation.write(cleared_end)[region.length as usize..].fill(0);
            self.frame_work.cleared += (cleared_end - region.length as usize) as u64;
            for offset in (region.length..length).step_by(PAGE) {
                let frame = self.frame(region.allocation, offset as usize);
                let address = base + offset;
                self.map(address, frame, READ | WRITE, index)
                    .map_err(|_| ())?;
                self.maps
                    .borrow_mut()
                    .get_mut(&(address >> 12))
                    .unwrap()
                    .ranges
                    .push(region.range.clone());
            }
        } else {
            for address in (base + length..base + region.length).step_by(PAGE) {
                self.unmap(address, index);
            }
        }
        region.length = length;
        region.range.end.set(base + length);
        self.lookups.set(None);
        Ok(())
    }
    /// Loader-only initialization of newly installed frames. No execute
    /// placement exists yet; readonly ELF pages do not require guest W access.
    /// Initialize one admitted file payload in its still-owned contiguous run.
    /// The image loader creates and maps the whole run before publishing it;
    /// there are no executable subscriptions or outstanding address receipts yet.
    /// The original frame lease identifies its allocation, never a host pointer.
    #[inline(never)]
    pub(crate) fn initialize_payload(
        &mut self,
        first: FrameHandle,
        offset: usize,
        bytes: &[u8],
    ) -> Result<(), ()> {
        let frame = self.frames.get(first.slot as usize).ok_or(())?;
        if !frame.live || frame.generation != first.generation {
            return Err(());
        }
        let begin = frame.offset.checked_add(offset).ok_or(())?;
        let end = begin.checked_add(bytes.len()).ok_or(())?;
        let allocation = &mut self.allocations[frame.allocation];
        if end > allocation.len() {
            return Err(());
        }
        let target = &mut allocation.write(end)[begin..];
        target.copy_from_slice(bytes);
        self.frame_work.copied += bytes.len() as u64;
        Ok(())
    }

    fn release(&mut self, handle: FrameHandle) {
        let f = &mut self.frames[handle.slot as usize];
        f.aliases -= 1;
        if f.aliases == 0 {
            f.live = false;
            if f.generation < u32::MAX {
                self.free.push(handle.slot);
            }
            let allocation = &mut self.allocations[f.allocation];
            allocation.live_frames -= 1;
            if allocation.live_frames == 0 && !allocation.reserved {
                self.free_allocations
                    .entry(allocation.len())
                    .or_default()
                    .push(f.allocation);
            }
        }
    }
    pub(crate) fn pristine_elf(&self) -> bool {
        self.frames.is_empty()
            && self.next_mapping == 0
            && self.next_range == 0
            && self.external.is_none()
            && self.lookup_slot.is_none()
            && self.lookups.get().is_none()
    }

    /// Initial, disjoint mappings are affine runs in the ordinary page table.
    /// Each page keeps its real frame generation and mapping identity. Only a
    /// later mutation of an existing mapping takes an explicit replacement.
    pub(crate) fn install_load_extent(
        &mut self,
        lo: u64,
        frames: &[FrameHandle],
        permissions: u8,
        ranges: &[Rc<LogicalRange>],
        index: &mut SpanIndex,
        initial: bool,
    ) -> Result<(), &'static str> {
        if !initial {
            return self.replace_load_extent(lo, frames, permissions, ranges, index);
        }
        let first = frames[0];
        let hi = lo + frames.len() as u64;
        let backing = &mut self.frames[first.slot as usize..first.slot as usize + frames.len()];
        let allocation = backing[0].allocation;
        let offset = backing[0].offset;
        let mapping = self.next_mapping;
        self.next_mapping = mapping.checked_add(frames.len() as u32).ok_or("mapping capacity")?;
        for (i, frame) in backing.iter_mut().enumerate() {
            debug_assert!(frame.live && frame.generation == first.generation && frame.aliases == 0
                && frames[i].slot == first.slot + i as u32 && frame.allocation == allocation
                && frame.offset == offset + i * PAGE);
            frame.aliases = 1;
        }
        self.word_read_page.set(None);
        self.lookups.set(None);
        self.maps.borrow_mut().install_initial_extent(InitialExtent {
            lo, hi, first, mapping, permissions, offset, allocation,
            base: self.allocations[allocation].base.clone(),
            ranges: ranges.to_vec(), retired: RetiredPages::new(lo, frames.len()),
        });
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn replace_load_extent(
        &mut self,
        lo: u64,
        frames: &[FrameHandle],
        permissions: u8,
        ranges: &[Rc<LogicalRange>],
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        for (delta, &frame) in frames.iter().enumerate() {
            let page = lo + delta as u64;
            self.map(page << 12, frame, permissions, index)?;
            self.maps.borrow_mut().get_mut(&page).unwrap().ranges.extend_from_slice(ranges);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn register_load_tail(
        &mut self,
        lo: u64,
        frames: &[FrameHandle],
        permissions: u8,
        _source_lo: u64,
        _source_hi: u64,
    ) {
        self.install_load_extent(lo, frames, permissions, &[], &mut SpanIndex::new(crate::runtime::Engine::SPAN_CAPACITY), true)
            .expect("test layout");
    }

    pub fn map(
        &mut self,
        address: u64,
        frame: FrameHandle,
        permissions: u8,
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        if address & 4095 != 0 || permissions & !7 != 0 {
            return Err("invalid mapping");
        }
        let f = self
            .frames
            .get(frame.slot as usize)
            .ok_or("unknown frame")?;
        if !f.live || f.generation != frame.generation {
            return Err("obsolete frame");
        }
        let page = address >> 12;
        self.word_read_page.set(None);
        let old = self.maps.borrow().view(page).map(|m| (m.id, m.frame));
        self.lookups.set(None);
        let id = if let Some(ref old) = old {
            index.remap(old.0);
            old.0
        } else {
            let id = self.next_mapping;
            self.next_mapping = self.next_mapping.checked_add(1).ok_or("mapping capacity")?;
            id
        };
        if old.as_ref().is_none_or(|m| m.1 != frame) {
            self.frames[frame.slot as usize].aliases = self.frames[frame.slot as usize]
                .aliases
                .checked_add(1)
                .ok_or("alias capacity")?;
            if let Some(old) = old {
                self.release(old.1);
            }
        }
        self.maps.borrow_mut().insert(
            page,
            Mapping {
                frame,
                permissions,
                id,
                base: self.allocations[self.frames[frame.slot as usize].allocation]
                    .base
                    .clone(),
                offset: self.frames[frame.slot as usize].offset,
                allocation: self.frames[frame.slot as usize].allocation,
                ranges: Vec::new(),
            },
        );
        Ok(())
    }
    pub fn unmap(&mut self, address: u64, index: &mut SpanIndex) {
        self.word_read_page.set(None);
        self.lookups.set(None);
        let mapping = self.maps.borrow_mut().remove(&(address >> 12));
        if let Some((id, frame)) = mapping {
            index.remap(id);
            self.release(frame);
        }
    }
    pub fn mapped(&self, address: u64) -> bool {
        self.maps.borrow().contains_key(&(address >> 12))
    }
    pub fn protect(
        &mut self,
        address: u64,
        permissions: u8,
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        if address & 4095 != 0 || permissions & !7 != 0 {
            return Err("invalid mapping");
        }
        self.lookups.set(None);
        self.word_read_page.set(None);
        let mut maps = self.maps.borrow_mut();
        let m = maps.get_mut(&(address >> 12)).ok_or("unmapped page")?;
        index.remap(m.id);
        m.permissions = permissions;
        Ok(())
    }
    pub(crate) fn frame_work(&self) -> FrameWork {
        self.frame_work
    }
    pub fn resident_frames(&self) -> usize {
        self.frames.len()
    }
    #[inline(never)]
    fn source(&self, address: u64, access: u8) -> Result<ByteSource, Fault> {
        let fail = |present| Fault {
            address,
            access,
            present,
        };
        let maps = self.maps.borrow();
        let m = maps.view(address >> 12).ok_or_else(|| fail(false))?;
        if m.permissions & access != access {
            return Err(fail(true));
        }
        Ok(ByteSource {
            frame: m.frame.slot,
            offset: (address & 4095) as u16,
            mapping: m.id,
        })
    }
    /// The direct view shares the authoritative page map, not CPU state. It is
    /// weak: dropping the owner also revokes every previously exported view.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn address_view(&self) -> AddressView {
        AddressView {
            maps: Rc::downgrade(&self.maps),
            lookups: self.lookups.clone(),
        }
    }
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn address_hook(&mut self, slot: Option<u32>) {
        self.lookup_slot = slot;
        self.lookups.set(None);
    }
    #[cfg(target_arch = "wasm32")]
    fn host_span(
        &self,
        address: u64,
        length: usize,
        access: u8,
    ) -> Result<Option<ResolvedSpan>, Fault> {
        let Some(slot) = self.lookup_slot else {
            return Ok(None);
        };
        let request = LookupRequest {
            address,
            length,
            access,
            resolved: None,
        };
        self.lookups.set(Some(request));
        let permission = ((access & READ) << 2) | (access & WRITE) | ((access & EXECUTE) >> 2);
        // The host bridge has this exact type. It may resolve this one requested
        // operand through the owner's public address function, not execute it.
        let lookup: extern "C" fn(u64, u64, u32) -> i32 =
            unsafe { std::mem::transmute(slot as usize) };
        let pointer = lookup(address, length as u64, permission as u32);
        let resolved = self.lookups.take().and_then(|r| r.resolved);
        match resolved {
            Some(span) if span.pointer as u32 == pointer as u32 && pointer != -1 => Ok(Some(span)),
            _ => Err(Fault {
                address,
                access,
                present: false,
            }),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn host_span(&self, _: u64, _: usize, _: u8) -> Result<Option<ResolvedSpan>, Fault> {
        Ok(None)
    }
    fn read_span(&self, source: ByteSource, length: usize) -> u64 {
        let mut bytes = [0; 8];
        let frame = &self.frames[source.frame as usize];
        let first = frame.offset + source.offset as usize;
        let allocation = &self.allocations[frame.allocation];
        if first >= allocation.base.initialized() {
            return 0;
        }
        bytes[..length].copy_from_slice(&allocation.read(first + length)[first..]);
        u64::from_le_bytes(bytes)
    }
    fn write_span(&mut self, span: ResolvedSpan, length: usize, value: u64, index: &mut SpanIndex) {
        let first_length = length.min(PAGE - span.source.offset as usize);
        index.write(span.source.frame, span.source.offset, first_length);
        if let Some(last) = span.last {
            index.write(last.frame, 0, length - first_length);
        }
        let frame = &self.frames[span.source.frame as usize];
        let first = frame.offset + span.source.offset as usize;
        self.allocations[frame.allocation].write(first + length)[first..]
            .copy_from_slice(&value.to_le_bytes()[..length]);
    }
    fn word_span(&self, address: u64, access: u8) -> Result<ResolvedSpan, Fault> {
        if let Some(span) = self.host_span(address, 8, access)? {
            return Ok(span);
        }
        self.address_view().span(address, 8, access).ok_or(Fault {
            address,
            access,
            present: self.mapped(address),
        })
    }
    /// One source snapshot, then one full destination check and write. The
    /// static process profile keeps each word inside a single logical mapping;
    /// the core and externally owned OS retain their broader page contracts.
    pub(crate) fn stack_word(
        &mut self,
        source: u64,
        destination: u64,
        single_mapping: bool,
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if single_mapping && self.external.is_none() {
            let span = self.word_span(source, READ)?;
            let value = self.read_span(span.source, 8);
            let destination = self.word_span(destination, WRITE)?;
            self.write_span(destination, 8, value, index);
            Ok(())
        } else {
            let value = self.read(source, 8)?;
            self.write(destination, 8, value, index)
        }
    }
    /// Resolve the complete small operand before its first effect. Kept as a
    /// cold syscall boundary; ordinary CPU loads and stores do not call it.
    #[inline(never)]
    fn syscall_span(&self, address: u64, length: usize, access: u8) -> Result<SyscallSpan, Fault> {
        assert!((1..=9).contains(&length));
        address.checked_add(length as u64 - 1).ok_or(Fault {
            address,
            access,
            present: false,
        })?;
        let first = self.source(address, access)?;
        let first_length = length.min(PAGE - first.offset as usize);
        let last = if first_length < length {
            self.source(address + first_length as u64, access)?
        } else {
            first
        };
        Ok(SyscallSpan {
            sources: [first, last],
            first_length,
            length,
        })
    }
    /// Resolve the allowed prefix of one small syscall output. Unlike a CPU
    /// operand, completed bytes remain visible if a later page is denied.
    /// The returned receipt is consumed under this same exclusive Memory borrow.
    #[inline(never)]
    fn timespec_span(&self, address: u64) -> Result<(SyscallSpan, Option<Fault>), Fault> {
        let length = 16;
        let first = self.source(address, WRITE)?;
        let first_length = length.min(PAGE - first.offset as usize);
        let mut span = SyscallSpan {
            sources: [first, first],
            first_length,
            length: first_length,
        };
        if first_length == length {
            return Ok((span, None));
        }
        let next = address.checked_add(first_length as u64).ok_or(Fault {
            address,
            access: WRITE,
            present: false,
        });
        match next.and_then(|at| self.source(at, WRITE)) {
            Ok(last) => {
                span.sources[1] = last;
                span.length = length;
                Ok((span, None))
            }
            Err(fault) => Ok((span, Some(fault))),
        }
    }
    fn commit_syscall_span(&mut self, span: SyscallSpan, bytes: &[u8], index: &mut SpanIndex) {
        debug_assert_eq!(span.length, bytes.len());
        let mut done = 0;
        for (source, length) in [
            (span.sources[0], span.first_length),
            (span.sources[1], span.length - span.first_length),
        ] {
            if length == 0 {
                continue;
            }
            index.write(source.frame, source.offset, length);
            let start = source.offset as usize;
            self.frame_bytes_mut(source.frame)[start..start + length]
                .copy_from_slice(&bytes[done..done + length]);
            done += length;
        }
    }
    /// The declared Linux realtime copy-out commits the writable byte prefix,
    /// not two atomic words. A normal in-page timespec has one permission lookup
    /// and one slice copy. Cross-page receipts retain each page's own authority.
    pub(crate) fn write_time(
        &mut self,
        address: u64,
        bytes: &[u8; 16],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(memory) = &self.external {
            // External OS instances normally handle syscalls themselves. If
            // used directly, their own per-operation authority remains final.
            for (i, byte) in bytes.iter().enumerate() {
                let at = address.checked_add(i as u64).ok_or(Fault {
                    address,
                    access: WRITE,
                    present: false,
                })?;
                memory.write(at, std::slice::from_ref(byte))?;
            }
            return Ok(());
        }
        let (span, fault) = self.timespec_span(address)?;
        let length = span.length;
        self.commit_syscall_span(span, &bytes[..length], index);
        fault.map_or(Ok(()), Err)
    }
    /// Linux saved IDs commit each full word in argument order. Distinct words
    /// may alias; a later denied word leaves earlier completed words visible.
    pub(crate) fn write_id(
        &mut self,
        address: u64,
        id: u32,
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.write(address, &id.to_le_bytes());
        }
        let span = self.syscall_span(address, 4, WRITE)?;
        self.commit_syscall_span(span, &id.to_le_bytes(), index);
        Ok(())
    }
    /// The fixed controlling-terminal name including its terminator is nine
    /// bytes. Resolve that ordinary case once. At a page seam, consume only the
    /// authorized prefix and ask for the next page only if no NUL was found.
    /// Longer declared VFS paths use the same scanner without a second read.
    pub(crate) fn pathname(&self, address: u64) -> Result<Vec<u8>, i64> {
        let mut bytes = Vec::new();
        while bytes.len() < PAGE {
            let at = address.checked_add(bytes.len() as u64).ok_or(-14)?;
            if let Some(m) = &self.external {
                let mut byte = [0];
                m.read(at, &mut byte).map_err(|_| -14)?;
                if byte[0] == 0 {
                    return Ok(bytes);
                }
                bytes.push(byte[0]);
                continue;
            }
            let length = 9.min(PAGE - bytes.len()).min(PAGE - (at & 4095) as usize);
            let span = self.syscall_span(at, length, READ).map_err(|_| -14)?;
            let source = span.sources[0];
            let start = source.offset as usize;
            // Never fetch a byte after the terminating NUL, including when
            // that terminator is the last readable byte of a page.
            for offset in start..start + length {
                let byte = self.frame_bytes(source.frame)[offset];
                if byte == 0 {
                    return Ok(bytes);
                }
                bytes.push(byte);
            }
        }
        Err(-36)
    }
    #[inline(never)]
    pub fn fetch(&self,address:u64)->Result<(u8,ByteSource),Fault> {
        if let Some(ext)=&self.external {return Self::fetch_external(ext.as_ref(),address);}
        let s=self.source(address,EXECUTE)?;
        Ok((self.frame_bytes(s.frame)[usize::from(s.offset)],s))
    }
    #[cold] #[inline(never)]
    fn fetch_external(x:&dyn ExternalMemory,address:u64)->Result<(u8,ByteSource),Fault>{x.fetch(address)}
    // Only resident mappings grant a whole page. An external grant can end at
    // any byte and its provider is consulted for each byte actually requested.
    #[inline]
    pub(crate) fn fetch_slice(&self,address:u64)->Result<Option<(&[u8],ByteSource)>,Fault>{
        if self.external.is_some(){return Ok(None);}
        let s=self.source(address,EXECUTE)?;
        Ok(Some((&self.frame_bytes(s.frame)[usize::from(s.offset)..],s)))
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn fold_readable_words(&self, address: u64, limit: u32) -> Result<Option<(u64, u64, u32)>, Fault> {
        let offset = address as usize & (PAGE - 1);
        let maximum = (limit as usize).saturating_mul(8);
        let extent = self.maps.borrow().original_read_extent(address, maximum);
        let (bytes, words) = if let Some((allocation, start, length)) = extent {
            let allocation = &self.allocations[allocation];
            let words = length / 8;
            // Keep a full final word even when only its leading bytes were
            // exposed. The suffix contributes zero to the modular sum.
            let known = allocation.base.initialized().saturating_sub(start).div_ceil(8);
            let used = known.min(words);
            if used == 0 {
                return Ok((words != 0).then_some((0, 0, words as u32)));
            }
            (&allocation.read(start + used * 8)[start..], words)
        } else {
            let words = maximum.min(PAGE - offset) / 8;
            if words == 0 {
                return Ok(None);
            }
            let source = self.source(address, READ)?;
            (&self.frame_bytes(source.frame)[offset..offset + words * 8], words)
        };
        let Some((rest, last)) = bytes.split_last_chunk::<8>() else { return Ok(None) };
        let last = u64::from_le_bytes(*last);
        let total = last.wrapping_add(unsafe { sum_wasm_words(rest) });
        let loaded = if bytes.len() / 8 == words { last } else { 0 };
        Ok(Some((total, loaded, words as u32)))
    }

    /// Cache page authority, not the bytes. Mapping operations clear the
    /// hint before changing permissions or recycling frames.
    fn read_resident_word(&self, address: u64, offset: usize) -> Result<u64, Fault> {
        let page = address >> 12;
        let frame = if let Some(cached) = self.word_read_page.get()
            && cached.guest_page == page
        {
            cached.frame_slot
        } else {
            let frame = self.source(address, READ)?.frame;
            self.word_read_page.set(Some(ReadableWordPage { guest_page: page, frame_slot: frame }));
            frame
        };
        // An interrupted fold may read one word on the scalar path. Its
        // page still needs authorization, but a zero word needs no storage.
        let f = &self.frames[frame as usize];
        let begin = f.offset + offset;
        let allocation = &self.allocations[f.allocation];
        if begin >= allocation.base.initialized() {
            return Ok(0);
        }
        let bytes = &allocation.read(begin + 8)[begin..];
        Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
    }

    pub fn read(&self, address: u64, length: usize) -> Result<u64, Fault> {
        assert!(length <= 8);
        if let Some(m) = &self.external {
            let mut bytes = [0; 8];
            m.read(address, &mut bytes[..length])?;
            return Ok(u64::from_le_bytes(bytes));
        }
        let offset = address as usize & (PAGE - 1);
        if self.lookup_slot.is_none() && length == 8 && offset <= PAGE - 8 {
            return self.read_resident_word(address, offset);
        }
        if let Some(span) = self.host_span(address, length, READ)? {
            return Ok(self.read_span(span.source, length));
        }
        // Each resident page has a single permission and frame. A hook or
        // external provider may grant less and must resolve the operand first.
        if length != 0 && length <= PAGE - (address as usize & (PAGE - 1)) {
            return Ok(self.read_span(self.source(address, READ)?, length));
        }
        let mut value = 0;
        for i in 0..length {
            let a = address.checked_add(i as u64).ok_or(Fault {
                address,
                access: READ,
                present: false,
            })?;
            let s = self.source(a, READ)?;
            value |= (self.frame_bytes(s.frame)[s.offset as usize] as u64) << (i * 8);
        }
        Ok(value)
    }
    pub fn write(
        &mut self,
        address: u64,
        length: usize,
        value: u64,
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        assert!(length <= 8);
        if let Some(m) = &self.external {
            return m.write(address, &value.to_le_bytes()[..length]);
        }
        if let Some(span) = self.host_span(address, length, WRITE)? {
            self.write_span(span, length, value, index);
            return Ok(());
        }
        if length != 0 && length <= PAGE - (address as usize & (PAGE - 1)) {
            let source = self.source(address, WRITE)?;
            self.write_page_bytes(source, &value.to_le_bytes()[..length], index);
            return Ok(());
        }
        let mut sources = [ByteSource {
            frame: 0,
            offset: 0,
            mapping: 0,
        }; 8];
        for (i, s) in sources.iter_mut().take(length).enumerate() {
            let a = address.checked_add(i as u64).ok_or(Fault {
                address,
                access: WRITE,
                present: false,
            })?;
            *s = self.source(a, WRITE)?;
        }
        // Complete authorization before the first byte or invalidation commits.
        for (i, s) in sources.iter().take(length).enumerate() {
            index.write(s.frame, s.offset, 1);
            self.frame_bytes_mut(s.frame)[s.offset as usize] = (value >> (8 * i)) as u8;
        }
        Ok(())
    }
    /// Record what this synchronous write revoked in the current index.
    /// A successful receipt does not authorize the next operation.
    #[cfg(any(target_arch = "wasm32", test))]
    #[inline]
    pub(crate) fn write_with_disposition(
        &mut self,
        address: u64,
        length: usize,
        value: u64,
        index: &mut SpanIndex,
    ) -> Result<CommittedWrite, Fault> {
        let before = index.work().invalidated;
        self.write(address, length, value, index)?;
        Ok(if before == index.work().invalidated {
            CommittedWrite::UnchangedDependencies
        } else {
            CommittedWrite::RevokedDependencies
        })
    }

    // A resident vector read contained in one page needs a single lookup.
    fn vector_source(&self, address: u64, access: u8) -> Result<Option<ByteSource>, Fault> {
        let offset = address as usize & (PAGE - 1);
        if self.external.is_some() || self.lookup_slot.is_some() || offset > PAGE - 16 {
            return Ok(None);
        }
        self.source(address, access).map(Some)
    }

    pub(crate) fn read_vector(&self, address: u64) -> Result<[u8; 16], Fault> {
        let Some(source) = self.vector_source(address, READ)? else {
            return self.block(address);
        };
        let offset = usize::from(source.offset);
        let mut value = [0; 16];
        value.copy_from_slice(&self.frame_bytes(source.frame)[offset..offset + 16]);
        Ok(value)
    }

    pub(crate) fn write_vector(
        &mut self,
        address: u64,
        bytes: &[u8; 16],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if self.external.is_some() || self.lookup_slot.is_some() {
            return self.write_block(address, bytes, index);
        }
        let first = self.source(address, WRITE)?;
        let split = PAGE - usize::from(first.offset);
        if split >= bytes.len() {
            self.write_page_bytes(first, bytes, index);
            return Ok(());
        }
        // Check both pages in guest order before changing bytes or watches.
        // Each half keeps its own frame, including aliases of the same frame.
        let next = address.checked_add(split as u64).ok_or(Fault {
            address,
            access: WRITE,
            present: false,
        })?;
        let second = self.source(next, WRITE)?;
        self.write_page_bytes(first, &bytes[..split], index);
        self.write_page_bytes(second, &bytes[split..], index);
        Ok(())
    }

    pub fn block<const N: usize>(&self, address: u64) -> Result<[u8; N], Fault> {
        let mut result = [0; N];
        if let Some(m) = &self.external {
            m.read(address, &mut result)?;
            return Ok(result);
        }
        for (i, b) in result.iter_mut().enumerate() {
            let at = address.checked_add(i as u64).ok_or(Fault {
                address,
                access: READ,
                present: false,
            })?;
            let s = self.source(at, READ)?;
            *b = self.frame_bytes(s.frame)[s.offset as usize];
        }
        Ok(result)
    }
    pub fn write_block<const N: usize>(
        &mut self,
        address: u64,
        bytes: &[u8; N],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.write(address, bytes);
        }
        let mut sources = [ByteSource {
            frame: 0,
            offset: 0,
            mapping: 0,
        }; N];
        for (i, s) in sources.iter_mut().enumerate() {
            let at = address.checked_add(i as u64).ok_or(Fault {
                address,
                access: WRITE,
                present: false,
            })?;
            *s = self.source(at, WRITE)?;
        }
        for (s, &b) in sources.iter().zip(bytes) {
            index.write(s.frame, s.offset, 1);
            self.frame_bytes_mut(s.frame)[s.offset as usize] = b;
        }
        Ok(())
    }
    /// The caller has authorized this entire page-local slice. An eligible
    /// physical alias may be executable even when the writer is not.
    fn write_page_bytes(&mut self, source: ByteSource, bytes: &[u8], index: &mut SpanIndex) {
        let offset = usize::from(source.offset);
        let dst = &mut self.frame_bytes_mut(source.frame)[offset..offset + bytes.len()];
        if index.advance_if_unwatched_frame(source.frame, bytes.len() as u16) {
            dst.copy_from_slice(bytes);
        } else {
            // Preserve one notification per accepted byte, in address order.
            for (i, (slot, &value)) in dst.iter_mut().zip(bytes).enumerate() {
                index.write(source.frame, (offset + i) as u16, 1);
                *slot = value;
            }
        }
    }
    /// uname is a Linux copy-out, not an atomic CPU store. A later fault
    /// leaves the authorized prefix, including writes through aliases.
    pub(crate) fn write_uname(
        &mut self,
        address: u64,
        record: &[u8; 390],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(owner) = &self.external {
            return owner.write(address, record);
        }
        // As with write_block, this syscall uses the resident page map, not
        // the connected operand lookup hook. Each page has its own authority.
        let mut done = 0;
        while done < record.len() {
            let at = address.checked_add(done as u64).ok_or(Fault {
                address,
                access: WRITE,
                present: false,
            })?;
            // The last Linux user page ends at this page-aligned boundary,
            // even if an embedding has installed a mapping beyond it.
            if at >= crate::process::syscalls::USER_END {
                return Err(Fault {
                    address: at,
                    access: WRITE,
                    present: false,
                });
            }
            let source = self.source(at, WRITE)?;
            let n = (PAGE - source.offset as usize).min(record.len() - done);
            self.write_page_bytes(source, &record[done..done + n], index);
            done += n;
        }
        Ok(())
    }
    /// Commit exactly the writable prefix of a file read. A resident mapping
    /// has one permission and one stable physical frame for the entire page.
    /// No authorization of a later page may prevent an earlier byte's commit.
    #[inline(never)]
    pub(crate) fn write_file_prefix(&mut self, address: u64, bytes: &[u8], index: &mut SpanIndex) -> usize {
        if self.external.is_some() || self.lookup_slot.is_some() {
            // A provider or hook can observe, deny, or remap each operation.
            // Preserve the existing one-byte calls and their fault order.
            for (i, &value) in bytes.iter().enumerate() {
                if self.write(address.wrapping_add(i as u64), 1, u64::from(value), index).is_err() {
                    return i;
                }
            }
            return bytes.len();
        }
        let mut done = 0;
        while done < bytes.len() {
            let at = address.wrapping_add(done as u64);
            let Ok(src) = self.source(at, WRITE) else { break };
            let off = usize::from(src.offset);
            let n = (PAGE - off).min(bytes.len() - done);
            self.write_page_bytes(src, &bytes[done..done + n], index);
            done += n;
        }
        done
    }
    /// A syscall copy-out checks every page before any byte is changed. The
    /// private chunk list is consumed under the same exclusive memory borrow.
    pub fn write_bytes(
        &mut self,
        address: u64,
        bytes: &[u8],
        index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.write(address, bytes);
        }
        let mut chunks = Vec::new();
        let mut done = 0;
        while done < bytes.len() {
            let at = address.checked_add(done as u64).ok_or(Fault {
                address,
                access: WRITE,
                present: false,
            })?;
            let source = self.source(at, WRITE)?;
            let length = (PAGE - source.offset as usize).min(bytes.len() - done);
            chunks.push((source, done, length));
            done += length;
        }
        for (source, start, length) in chunks {
            index.write(source.frame, source.offset, length);
            let offset = source.offset as usize;
            self.frame_bytes_mut(source.frame)[offset..offset + length]
                .copy_from_slice(&bytes[start..start + length]);
        }
        Ok(())
    }
    /// Length of the immediately accessible prefix, checked one page at a time.
    pub fn prefix(&self, address: u64, length: usize, access: u8) -> usize {
        if let Some(m) = &self.external {
            if length == 0 {
                return 0;
            }
            let allowed =
                |n| address.checked_add(n as u64 - 1).is_some() && m.permits(address, n, access);
            if allowed(length) {
                return length;
            }
            let (mut lo, mut hi) = (0, length);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if allowed(mid) { lo = mid } else { hi = mid }
            }
            return lo;
        }
        let mut done = 0;
        while done < length {
            let Some(at) = address.checked_add(done as u64) else {
                break;
            };
            let Ok(source) = self.source(at, access) else {
                break;
            };
            done += (PAGE - source.offset as usize).min(length - done);
        }
        done
    }
    /// Borrow only for an immediate, synchronous snapshot. Zero-length,
    /// external and hooked offers keep the original owned read.
    #[inline(never)]
    pub(crate) fn output_slice(&self, address: u64, length: usize) -> Result<Option<&[u8]>, Fault> {
        if self.external.is_some() || self.lookup_slot.is_some() || length == 0 {
            return Ok(None);
        }
        let offset = (address & (PAGE as u64 - 1)) as usize;
        if length > PAGE - offset {
            return Ok(self.output_run(address, length));
        }
        let source = self.source(address, READ)?;
        Ok(Some(&self.frame_bytes(source.frame)[offset..offset + length]))
    }

    /// The same range, read access on every page and consecutive bytes in
    /// one allocation are all required. Otherwise bytes() decides the first
    /// fault or gathers the original offer, including across disjoint runs.
    #[inline(never)]
    fn output_run(&self, address: u64, length: usize) -> Option<&[u8]> {
        if self.lookups.get().is_some() {
            return None;
        }
        let span = self.address_view().span(address, length as u64, READ)?;
        let frame = &self.frames[span.source.frame as usize];
        let start = frame.offset.checked_add(span.source.offset as usize)?;
        Some(&self.allocations[frame.allocation].read(start.checked_add(length)?)[start..])
    }
    pub fn bytes(&self, address: u64, length: usize) -> Result<Vec<u8>, Fault> {
        if let Some(m) = &self.external {
            let mut bytes = vec![0; length];
            m.read(address, &mut bytes)?;
            return Ok(bytes);
        }
        let mut result = Vec::with_capacity(length);
        let mut done = 0;
        while done < length {
            let at = address.checked_add(done as u64).ok_or(Fault {
                address,
                access: READ,
                present: false,
            })?;
            let source = self.source(at, READ)?;
            let offset = source.offset as usize;
            let count = (PAGE - offset).min(length - done);
            result.extend_from_slice(&self.frame_bytes(source.frame)[offset..offset + count]);
            done += count;
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "../../test/unit/memory/address.rs"]
mod address_tests;

#[cfg(test)]
#[path = "../../test/unit/memory/two_level_map.rs"]
mod two_level_map_tests;
#[cfg(test)]
#[path = "../../test/unit/memory/file_prefix.rs"]
mod file_prefix_tests;

#[cfg(test)]
#[path = "../../test/unit/memory/initial_extent.rs"]
mod initial_extent_tests;

#[cfg(test)]
#[path = "../../test/unit/memory/scalar.rs"]
mod scalar_tests;

#[cfg(test)]
#[path = "../../test/unit/memory/vector.rs"]
mod vector_tests;

#[cfg(test)]
#[path = "../../test/unit/memory/uname.rs"]
mod uname_tests;


#[cfg(target_arch = "wasm32")]
#[target_feature(enable = "simd128")]
unsafe fn sum_wasm_words(bytes: &[u8]) -> u64 {
    use core::arch::wasm32::{i64x2_add, i64x2_extract_lane, i64x2_splat, v128, v128_load};
    let zero = i64x2_splat(0);
    let [mut a,mut b,mut c,mut d] = [zero;4];
    let (blocks, remainder) = bytes.as_chunks::<64>();
    for block in blocks {
        let p = block.as_ptr();
        // Every load is inside a checked 64-byte block of this borrowed extent.
        a = i64x2_add(a, unsafe { v128_load(p.cast::<v128>()) });
        b = i64x2_add(b, unsafe { v128_load(p.add(16).cast::<v128>()) });
        c = i64x2_add(c, unsafe { v128_load(p.add(32).cast::<v128>()) });
        d = i64x2_add(d, unsafe { v128_load(p.add(48).cast::<v128>()) });
    }
    let paired = i64x2_add(i64x2_add(a,b),i64x2_add(c,d));
    let folded = i64x2_extract_lane::<0>(paired).wrapping_add(i64x2_extract_lane::<1>(paired)) as u64;
    remainder.as_chunks::<8>().0.iter().fold(folded, |sum, word| sum.wrapping_add(u64::from_le_bytes(*word)))
}
