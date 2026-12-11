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
mod repeated;
pub const PAGE: usize = 4096;
pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
pub use crate::fetch::{EXECUTE, Fault};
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
struct Allocation {
    bytes: Vec<u8>,
    base: Rc<Cell<usize>>,
    live_frames: usize,
    reserved: bool,
}
/// A logical reservation is distinct from its physical allocation and from the
/// permissions of each page. ELF intervals sharing a page keep separate IDs.
struct LogicalRange {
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
    base: Rc<Cell<usize>>,
    offset: usize,
    allocation: usize,
    ranges: Vec<Rc<LogicalRange>>,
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
    maps: Weak<RefCell<BTreeMap<u64, Mapping>>>,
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
        let m = maps.get(&(address >> 12))?;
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
        let pointer = m
            .base
            .get()
            .checked_add(m.offset)?
            .checked_add((address & 4095) as usize)?;
        let mut page = (address & !4095).checked_add(PAGE as u64)?;
        while page < end {
            let next = maps.get(&(page >> 12))?;
            if next.permissions & access != access
                || next.allocation != m.allocation
                || !next.ranges.iter().any(|r| r.id == range.id)
                || next.base.get().checked_add(next.offset)?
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
#[derive(Default)]
pub struct Memory {
    frames: Vec<Frame>,
    allocations: Vec<Allocation>,
    free_allocations: BTreeMap<usize, Vec<usize>>,
    next_range: u64,
    free: Vec<u32>,
    maps: Rc<RefCell<BTreeMap<u64, Mapping>>>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    lookups: Rc<Cell<Option<LookupRequest>>>,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    lookup_slot: Option<u32>,
    next_mapping: u32,
    frame_work: FrameWork,
    external: Option<Box<dyn ExternalMemory>>,
}
impl Memory {
    pub fn external(source: Box<dyn ExternalMemory>) -> Self {
        Self {
            external: Some(source),
            ..Self::default()
        }
    }
    // Only the resident single-owner RAM has unobservable reads. A connected
    // address hook or an external reader can observe even repeated equal EAs.
    #[cfg(target_arch = "wasm32")]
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
        &self.allocations[frame.allocation].bytes[frame.offset..frame.offset + PAGE]
    }
    fn frame_bytes_mut(&mut self, slot: u32) -> &mut [u8] {
        let frame = &self.frames[slot as usize];
        &mut self.allocations[frame.allocation].bytes[frame.offset..frame.offset + PAGE]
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
            let previous = allocation.bytes.len();
            if bytes > previous {
                allocation.base.set(0);
                allocation.bytes.resize(bytes, 0);
                allocation.base.set(allocation.bytes.as_ptr() as usize);
                self.frame_work.allocated_zeroed += (bytes - previous) as u64;
            }
            let cleared = bytes.min(previous);
            allocation.bytes[..cleared].fill(0);
            self.frame_work.cleared += cleared as u64;
            return id;
        }
        let bytes = vec![0; bytes];
        let base = Rc::new(Cell::new(bytes.as_ptr() as usize));
        self.frame_work.allocated_zeroed += bytes.len() as u64;
        let id = self.allocations.len();
        self.allocations.push(Allocation {
            bytes,
            base,
            live_frames: 0,
            reserved: false,
        });
        id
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
    fn logical_range(&mut self, base: u64, end: u64) -> Rc<LogicalRange> {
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
    pub(crate) fn address_range(&mut self, base: u64, length: u64) {
        if let Some(end) = base.checked_add(length) {
            if length == 0 {
                return;
            }
            let range = self.logical_range(base, end);
            for (_, mapping) in self
                .maps
                .borrow_mut()
                .range_mut((base >> 12)..=((end - 1) >> 12))
            {
                mapping.ranges.push(range.clone());
            }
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
        let frames = self.new_frame_run(&vec![&[][..]; (length / PAGE as u64) as usize]);
        let allocation = self.frames[frames[0].slot as usize].allocation;
        self.allocations[allocation].reserved = growable;
        for (i, frame) in frames.into_iter().enumerate() {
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
                    .range((start >> 12)..((base + length) >> 12))
                    .next()
                    .is_some()
            {
                return Err(());
            }
            let new_length = usize::try_from(length).map_err(|_| ())?;
            self.lookups.set(None);
            let allocation = &mut self.allocations[region.allocation];
            debug_assert!(allocation.reserved);
            let old_storage = allocation.bytes.len();
            if new_length > old_storage {
                // Invalidate the published base before reallocating, then
                // publish its successor only after new bytes are initialized.
                allocation.base.set(0);
                allocation.bytes.resize(new_length, 0);
                allocation.base.set(allocation.bytes.as_ptr() as usize);
                self.frame_work.allocated_zeroed += (new_length - old_storage) as u64;
            }
            let cleared_end = new_length.min(old_storage);
            allocation.bytes[region.length as usize..cleared_end].fill(0);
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
        let target = self.allocations[frame.allocation]
            .bytes
            .get_mut(begin..end)
            .ok_or(())?;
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
                    .entry(allocation.bytes.len())
                    .or_default()
                    .push(f.allocation);
            }
        }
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
        let old = self.maps.borrow().get(&page).cloned();
        self.lookups.set(None);
        let id = if let Some(ref old) = old {
            index.remap(old.id);
            old.id
        } else {
            let id = self.next_mapping;
            self.next_mapping = self.next_mapping.checked_add(1).ok_or("mapping capacity")?;
            id
        };
        if old.as_ref().is_none_or(|m| m.frame != frame) {
            self.frames[frame.slot as usize].aliases = self.frames[frame.slot as usize]
                .aliases
                .checked_add(1)
                .ok_or("alias capacity")?;
            if let Some(old) = old {
                self.release(old.frame);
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
        self.lookups.set(None);
        let mapping = self.maps.borrow_mut().remove(&(address >> 12));
        if let Some(m) = mapping {
            index.remap(m.id);
            self.release(m.frame);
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
    fn source(&self, address: u64, access: u8) -> Result<ByteSource, Fault> {
        let fail = |present| Fault {
            address,
            access,
            present,
        };
        let maps = self.maps.borrow();
        let m = maps.get(&(address >> 12)).ok_or_else(|| fail(false))?;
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
    fn read_span(&self, span: ResolvedSpan, length: usize) -> u64 {
        let mut bytes = [0; 8];
        let frame = &self.frames[span.source.frame as usize];
        let first = frame.offset + span.source.offset as usize;
        bytes[..length]
            .copy_from_slice(&self.allocations[frame.allocation].bytes[first..first + length]);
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
        self.allocations[frame.allocation].bytes[first..first + length]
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
            let source = self.word_span(source, READ)?;
            let value = self.read_span(source, 8);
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
    pub fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault> {
        if let Some(m) = &self.external {
            return m.fetch(address);
        }
        let s = self.source(address, EXECUTE)?;
        Ok((self.frame_bytes(s.frame)[s.offset as usize], s))
    }
    pub fn read(&self, address: u64, length: usize) -> Result<u64, Fault> {
        assert!(length <= 8);
        if let Some(m) = &self.external {
            let mut bytes = [0; 8];
            m.read(address, &mut bytes[..length])?;
            return Ok(u64::from_le_bytes(bytes));
        }
        if let Some(span) = self.host_span(address, length, READ)? {
            return Ok(self.read_span(span, length));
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
    /// Borrow precisely the one resident mapping authorized for this read.
    /// Zero, external/hooked, and crossing offers keep the previous bytes() path.
    pub(crate) fn output_page(&self, address: u64, length: usize) -> Result<Option<&[u8]>, Fault> {
        let offset = (address & (PAGE as u64 - 1)) as usize;
        if self.external.is_some() || self.lookup_slot.is_some()
            || length == 0 || length > PAGE - offset
        {
            return Ok(None);
        }
        let source = self.source(address, READ)?;
        Ok(Some(&self.frame_bytes(source.frame)[offset..offset + length]))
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
mod address_tests {
    use super::*;
    #[test]
    fn contiguous_backing_is_page_sized_not_virtual_span_and_has_exact_range_authority() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let frames = memory.new_frame_run(&[&[1; PAGE], &[2; PAGE]]);
        let base = 0x1_0010_0000;
        for (i, frame) in frames.into_iter().enumerate() {
            memory
                .map(
                    base + i as u64 * PAGE as u64,
                    frame,
                    READ | WRITE,
                    &mut index,
                )
                .unwrap();
        }
        memory.address_range(base, 2 * PAGE as u64);
        assert_eq!(
            memory
                .allocations
                .iter()
                .map(|b| b.bytes.len())
                .sum::<usize>(),
            2 * PAGE
        );
        let view = memory.address_view();
        let pointer = view.resolve(base, 8192, READ).unwrap();
        assert_eq!(view.resolve(base + 4092, 8, READ), Some(pointer + 4092));
        memory
            .write(base + 4092, 8, 0x8877_6655_4433_2211, &mut index)
            .unwrap();
        assert_eq!(memory.read(base + 4092, 8).unwrap(), 0x8877_6655_4433_2211);
        memory.protect(base + 4096, READ, &mut index).unwrap();
        assert!(view.resolve(base + 4092, 8, WRITE).is_none());
        assert!(view.resolve(base + 4092, 8, READ).is_some());
        drop(memory);
        assert!(view.resolve(base, 8, READ).is_none());
    }
    #[test]
    fn logical_mapping_boundaries_are_not_merged_by_physical_adjacency() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let frames = memory.new_frame_run(&[&[], &[]]);
        for (i, frame) in frames.into_iter().enumerate() {
            memory
                .map(i as u64 * 4096, frame, READ | WRITE, &mut index)
                .unwrap();
            memory.address_range(i as u64 * 4096, 4096);
        }
        let view = memory.address_view();
        assert!(view.resolve(4092, 8, READ).is_none());
        assert!(view.resolve(0, 4096, READ).is_some());
        assert!(view.resolve(4096, 4096, READ).is_some());
    }
    #[test]
    fn an_operand_receipt_is_resolved_once_and_never_creates_write_permission() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let frame = memory.new_frame(&[0; 8]);
        memory.map(0, frame, READ, &mut index).unwrap();
        memory.address_range(0, 4096);
        let view = memory.address_view();
        memory.lookups.set(Some(LookupRequest {
            address: 0,
            length: 8,
            access: READ,
            resolved: None,
        }));
        assert!(view.resolve(0, 8, READ).is_some());
        assert!(view.resolve(0, 8, READ).is_none());
        assert!(memory.lookups.take().unwrap().resolved.is_some());
        memory.lookups.set(Some(LookupRequest {
            address: 0,
            length: 8,
            access: WRITE,
            resolved: None,
        }));
        assert!(view.resolve(0, 8, WRITE).is_none());
        assert!(memory.lookups.take().unwrap().resolved.is_none());
    }
    #[test]
    fn anonymous_reservations_keep_page_identity_across_protect_unmap_and_replacement() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let base = 0x7_0000_0000;
        memory
            .anonymous(base, 3 * PAGE as u64, READ | WRITE, false, &mut index)
            .unwrap();
        let view = memory.address_view();
        assert!(view.resolve(base, 3 * PAGE as u64, READ).is_some());
        memory
            .write(base + 4092, 8, 0x1234_5678_90ab_cdef, &mut index)
            .unwrap();
        memory.protect(base + 4096, READ, &mut index).unwrap();
        assert!(view.resolve(base + 4092, 8, READ).is_some());
        assert!(view.resolve(base + 4092, 8, WRITE).is_none());
        memory
            .protect(base + 4096, READ | WRITE, &mut index)
            .unwrap();
        assert!(view.resolve(base + 4092, 8, WRITE).is_some());
        memory.unmap(base + 4096, &mut index);
        assert!(view.resolve(base + 4092, 8, READ).is_none());
        assert!(view.resolve(base + 8192, 4096, READ).is_some());
        memory
            .anonymous(base + 4096, 4096, READ | WRITE, false, &mut index)
            .unwrap();
        assert!(view.resolve(base + 4096, 4096, READ | WRITE).is_some());
        assert!(view.resolve(base + 4092, 8, READ).is_none());
        assert!(view.resolve(base + 8188, 8, READ).is_none());
        assert_eq!(memory.read(base + 4096, 8).unwrap(), 0);
        memory
            .anonymous(base, 3 * PAGE as u64, READ | WRITE, false, &mut index)
            .unwrap();
        assert!(view.resolve(base, 3 * PAGE as u64, READ | WRITE).is_some());
    }
    #[test]
    fn growing_heap_preserves_bytes_and_reacquires_current_contiguous_backing() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let base = 0x6_0000_0000;
        let mut heap = memory
            .anonymous(base, 4096, READ | WRITE, true, &mut index)
            .unwrap();
        let view = memory.address_view();
        memory
            .write(base, 8, 0x1122_3344_5566_7788, &mut index)
            .unwrap();
        memory.lookups.set(Some(LookupRequest {
            address: base,
            length: 8,
            access: READ,
            resolved: None,
        }));
        assert!(view.resolve(base, 8, READ).is_some());
        memory
            .resize_anonymous(&mut heap, 8192, &mut index)
            .unwrap();
        assert!(memory.lookups.get().is_none());
        assert_eq!(memory.read(base, 8).unwrap(), 0x1122_3344_5566_7788);
        assert_eq!(memory.read(base + 4096, 8).unwrap(), 0);
        let pointer = memory.allocations[heap.allocation].bytes.as_ptr() as usize;
        assert_eq!(view.resolve(base + 4092, 8, READ), Some(pointer + 4092));
        memory
            .write(base + 4092, 8, 0xfedc_ba98_7654_3210, &mut index)
            .unwrap();
        memory
            .resize_anonymous(&mut heap, 4096, &mut index)
            .unwrap();
        assert!(view.resolve(base + 4092, 8, READ).is_none());
        memory
            .anonymous(base + 0x10000, 4096, READ | WRITE, false, &mut index)
            .unwrap();
        memory.write(base + 0x10000, 8, 73, &mut index).unwrap();
        memory
            .resize_anonymous(&mut heap, 8192, &mut index)
            .unwrap();
        assert_eq!(memory.read(base + 4096, 8).unwrap(), 0);
        assert_eq!(memory.read(base + 0x10000, 8).unwrap(), 73);
        assert!(view.resolve(base + 4092, 8, WRITE).is_some());
        memory.resize_anonymous(&mut heap, 0, &mut index).unwrap();
        assert!(view.resolve(base, 8, READ).is_none());
        memory
            .resize_anonymous(&mut heap, 4096, &mut index)
            .unwrap();
        assert_eq!(memory.read(base, 8).unwrap(), 0);
    }
    #[test]
    fn repeated_run_allocation_reuses_storage_and_retires_frame_handles() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let base = 0x7000_0000;
        for _ in 0..1000 {
            memory
                .anonymous(base, 4 * PAGE as u64, READ | WRITE, false, &mut index)
                .unwrap();
            let old = memory.maps.borrow().get(&(base >> 12)).unwrap().frame;
            memory.write(base, 8, 123, &mut index).unwrap();
            for page in 0..4 {
                memory.unmap(base + page * PAGE as u64, &mut index);
            }
            assert!(memory.map(base, old, READ, &mut index).is_err());
        }
        assert_eq!(memory.frames.len(), 4);
        assert_eq!(memory.allocations.len(), 1);
        assert_eq!(memory.allocations[0].bytes.len(), 4 * PAGE);
        assert_eq!(memory.free_allocations.len(), 1);
        memory
            .anonymous(base, 4 * PAGE as u64, READ | WRITE, false, &mut index)
            .unwrap();
        assert_eq!(memory.read(base, 8).unwrap(), 0);
    }
    #[test]
    fn distinct_subpage_elf_domains_do_not_admit_padding_or_cross_domain_words() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let frame = memory.new_frame(&[]);
        memory.map(4096, frame, READ | WRITE, &mut index).unwrap();
        memory.address_range(4104, 120);
        memory.address_range(4224, 128);
        let view = memory.address_view();
        assert!(view.resolve(4104, 120, READ).is_some());
        assert!(view.resolve(4224, 128, WRITE).is_some());
        assert!(view.resolve(4220, 8, READ).is_none());
        assert!(view.resolve(4096, 8, READ).is_none());
        assert!(view.resolve(4352, 8, WRITE).is_none());
        assert_eq!(memory.maps.borrow().get(&1).unwrap().ranges.len(), 2);
    }
    #[test]
    fn increasing_and_decreasing_unreferenced_runs_do_not_accumulate_old_allocations() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let base = 0x7000_0000;
        for pages in (1..=128u64).chain((1..128).rev()) {
            memory
                .anonymous(base, pages * PAGE as u64, READ | WRITE, false, &mut index)
                .unwrap();
            assert_eq!(memory.read(base + pages * PAGE as u64 - 8, 8).unwrap(), 0);
            memory
                .write(base + pages * PAGE as u64 - 8, 8, 123, &mut index)
                .unwrap();
            for page in 0..pages {
                memory.unmap(base + page * PAGE as u64, &mut index);
            }
        }
        assert_eq!(memory.allocations.len(), 1);
        assert_eq!(memory.allocations[0].bytes.len(), 128 * PAGE);
        assert_eq!(memory.frames.len(), 128);
    }
    #[test]
    fn payload_initialization_checks_the_owned_allocation_once_before_copying() {
        let mut memory = Memory::default();
        let mut index = SpanIndex::new(8);
        let frames = memory.new_frame_run(&[&[], &[], &[]]);
        for (n, frame) in frames.iter().enumerate() {
            memory
                .map(
                    0x10000 + n as u64 * PAGE as u64,
                    *frame,
                    READ | WRITE,
                    &mut index,
                )
                .unwrap();
        }
        let payload: Vec<_> = (0..9001).map(|i| (i * 17) as u8).collect();
        memory.initialize_payload(frames[0], 37, &payload).unwrap();
        for (i, byte) in payload.iter().enumerate() {
            assert_eq!(
                memory.read(0x10000 + 37 + i as u64, 1).unwrap(),
                *byte as u64
            );
        }
        assert_eq!(memory.read(0x10000 + 36, 1).unwrap(), 0);
        assert_eq!(
            memory.read(0x10000 + 37 + payload.len() as u64, 1).unwrap(),
            0
        );
        let allocation = memory.frames[frames[0].slot as usize].allocation;
        let before = memory.allocations[allocation].bytes.clone();
        assert!(
            memory
                .initialize_payload(frames[0], 3 * PAGE - 3, &[1; 4])
                .is_err()
        );
        assert!(
            memory
                .initialize_payload(frames[0], usize::MAX, &[1])
                .is_err()
        );
        assert_eq!(memory.allocations[allocation].bytes, before);
        for page in 0..3 {
            memory.unmap(0x10000 + page * PAGE as u64, &mut index);
        }
        assert!(memory.initialize_payload(frames[0], 0, &[1]).is_err());
        assert_eq!(memory.frame_work().copied, 9001);
    }
    #[test]
    fn time_copy_commits_every_allowed_prefix_without_changing_other_bytes() {
        let expected: [u8; 16] = std::array::from_fn(|i| (i as u8).wrapping_mul(17));
        let base = 0x10000;
        for next_permissions in [None, Some(READ), Some(READ | WRITE)] {
            for prefix in 0..=16 {
                let mut memory = Memory::default();
                let mut index = SpanIndex::new(8);
                let first = memory.new_frame(&[0xa5; PAGE]);
                let second = memory.new_frame(&[0x79; PAGE]);
                memory.map(base, first, READ | WRITE, &mut index).unwrap();
                if let Some(permissions) = next_permissions {
                    memory
                        .map(base + PAGE as u64, second, permissions, &mut index)
                        .unwrap();
                }
                let address = base + PAGE as u64 - prefix as u64;
                let result = memory.write_time(address, &expected, &mut index);
                let copied = if next_permissions == Some(READ | WRITE) {
                    16
                } else {
                    prefix
                };
                assert_eq!(result.is_ok(), copied == 16);
                let mut first_expected = [0xa5; PAGE];
                first_expected[PAGE - prefix..].copy_from_slice(&expected[..prefix]);
                assert_eq!(memory.frame_bytes(first.slot), first_expected);
                let mut second_expected = [0x79; PAGE];
                if copied == 16 {
                    second_expected[..16 - prefix].copy_from_slice(&expected[prefix..]);
                }
                assert_eq!(memory.frame_bytes(second.slot), second_expected);
            }
        }
    }
}
