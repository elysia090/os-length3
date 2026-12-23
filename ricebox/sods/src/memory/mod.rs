//! A local mapping grants access within a page. An external owner defines
//! its own access granularity and reports changes through its execution epoch.
use crate::memory::index::{ByteSource, SpanIndex};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod byte_stream;
pub mod index;
mod backing;
mod initial_extent;
mod page_table;
pub(crate) mod pages;
pub use pages::WordPages;
use backing::{Allocation, Backing};
use initial_extent::{InitialExtent, RetiredPages};
mod repeated;
pub use repeated::{Transfer, Progress};
#[cfg(any(target_arch = "wasm32", test))]
mod ticket;
use page_table::PageTable;
pub const PAGE: usize = 4096;
// Use page differences so a valid span ending at 2^64 need not form
// its exclusive byte address. Every run fits one backing allocation.
fn run_bytes(at: u64, end_page: u64, limit: usize) -> usize {
    (((end_page - (at >> 12)) * PAGE as u64 - (at & 4095)).min(limit as u64)) as usize
}

/// Load only the authorized bytes. Keep ordinary widths as a single
/// unaligned little-endian load, including at the end of a page.
#[inline]
pub(crate) fn load_word(bytes: &[u8]) -> u64 {
    match bytes.len() {
        1 => u64::from(bytes[0]),
        2 => u64::from(u16::from_le_bytes(bytes.try_into().unwrap())),
        4 => u64::from(u32::from_le_bytes(bytes.try_into().unwrap())),
        8 => u64::from_le_bytes(bytes.try_into().unwrap()),
        n => {
            let mut word = [0; 8];
            word[..n].copy_from_slice(bytes);
            u64::from_le_bytes(word)
        }
    }
}

/// Store exactly the authorized bytes in the same widths as load_word.
#[inline]
fn store_word(dst: &mut [u8], value: u64) {
    match dst.len() {
        1 => dst[0] = value as u8,
        2 => dst.copy_from_slice(&(value as u16).to_le_bytes()),
        4 => dst.copy_from_slice(&(value as u32).to_le_bytes()),
        8 => dst.copy_from_slice(&value.to_le_bytes()),
        n => dst.copy_from_slice(&value.to_le_bytes()[..n]),
    }
}

pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
pub use crate::cpu::fetch::{EXECUTE, Fault};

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
    fn view(&self, permissions: u8) -> MappingView<'_> {
        MappingView {
            frame: self.frame,
            permissions,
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
        let first = address >> 12;
        let final_page = (end - 1) >> 12;
        let (m, through) = if first == final_page { (maps.view(first)?, first + 1) } else { maps.run(first, access)? };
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
        let mut page = through;
        while page <= final_page {
            let (next, stop) = maps.run(page, access)?;
            if next.permissions & access != access
                || next.allocation != m.allocation
                || !next.ranges.iter().any(|r| r.id == range.id)
                || next.base.address().checked_add(next.offset)?
                    != pointer.checked_add(usize::try_from((page << 12) - address).ok()?)?
            {
                return None;
            }
            page = stop;
        }
        if first != final_page {
            let end = maps.view(final_page)?;
            last = Some(ByteSource { frame: end.frame.slot, offset: 0, mapping: end.id });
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
/// An owner may share its live counter. No copied value or pointer into a
/// borrowed page survives a call. Only the owner can advance the counter.
#[derive(Clone)]
pub struct ExecutionClock(Rc<Cell<u64>>);

impl ExecutionClock {
    pub(crate) fn new() -> Self { Self(Rc::new(Cell::new(4))) }
    #[inline]
    pub(crate) fn get(&self) -> u64 { self.0.get() }
    // The low two bits identify privilege and one of two translation
    // roots. A watched write expires all four combinations at once.
    pub(crate) fn advance(&self) { self.0.set(self.get() + 4); }
    pub(crate) fn switch_root(&self) { self.0.set(self.get() ^ 2); }
    pub(crate) fn set_user(&self, user: bool) {
        self.0.set((self.get() & !1) | u64::from(user));
    }
}

/// An external address space owns data and execution grants. Callbacks transport
/// only requested bytes; permission probes have no materialization side effect.
pub trait ExternalMemory {
    /// Opt in only if the shared page store implements the entire word
    /// contract, including faults and store notifications.
    fn word_pages(&self) -> Option<WordPages> { None }
    /// Opt in only for ordinary memory. Complete a whole-element prefix
    /// under one exclusive borrow, or decline without any visible effect.
    /// Device callbacks and delegated mappings keep per-operand checks.
    fn transfer(&self, _request: Transfer) -> Option<Progress> { None }
    fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault>;
    /// Commit the first byte and expose a nonempty contiguous prefix in
    /// the same frame. Only unobservable memory may supply further bytes.
    fn fetch_prefix(&self, address: u64, dst: &mut [u8]) -> Result<(ByteSource, usize), Fault> {
        let (byte, source) = self.fetch(address)?;
        dst[0] = byte;
        Ok((source, 1))
    }
    fn read(&self, address: u64, bytes: &mut [u8]) -> Result<(), Fault>;
    /// One scalar operand (up to eight bytes), including any observable
    /// reader call. RAM can consume it directly from its translated page.
    fn read_word(&self, address: u64, length: usize) -> Result<u64, Fault> {
        let mut bytes = [0; 8];
        self.read(address, &mut bytes[..length])?;
        Ok(u64::from_le_bytes(bytes))
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault>;
    fn write_word(&self, address: u64, length: usize, value: u64) -> Result<(), Fault> {
        self.write(address, &value.to_le_bytes()[..length])
    }
    fn permits(&self, address: u64, length: usize, access: u8) -> bool;
    fn check(&self, address: u64, length: usize, access: u8) -> Result<(), Fault> {
        if address.checked_add(length.saturating_sub(1) as u64).is_some() && self.permits(address, length, access) {
            Ok(())
        } else {
            Err(Fault { address, access, present: false })
        }
    }
    fn epoch(&self) -> u64;
    /// If supplied, this counter always equals epoch() for the lifetime of
    /// this owner. Other implementations retain their observable callback.
    fn execution_clock(&self) -> Option<ExecutionClock> { None }
    fn authorized(&self, address: u64, source: ByteSource) -> bool;
    /// A probe on a captured run must not consume the effects of a fetch.
    fn authorized_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        check_bytes(address, start, len, |a, s| self.authorized(a, s))
    }
    /// Reacquire a previously observed byte for actual instruction fetch.
    /// A paged owner may need to set accessed bits even if the same
    /// physical byte is visible again. Planning uses only authorized().
    fn refetch(&self, address: u64, source: ByteSource) -> bool {
        self.authorized(address, source)
    }
    /// Permission probes cover an aligned page, and a committed fetch
    /// establishes fetch effects throughout that page until epoch() changes.
    /// Both preserve the page offset. A probe never commits a fetch.
    /// Device hooks and nonuniform owners must decline.
    fn uniform_fetch_page(&self) -> bool { false }

    /// Consecutive physical offsets in one frame and one mapping. An owner
    /// may combine checks only when its permission and effects cover the run.
    fn refetch_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        check_bytes(address, start, len, |a, s| self.refetch(a, s))
    }
}

pub(crate) fn check_bytes(
    address: u64, start: ByteSource, len: u16, mut check: impl FnMut(u64, ByteSource) -> bool,
) -> bool {
    if usize::from(start.offset) + usize::from(len) > PAGE {
        return false;
    }
    (0..len).all(|delta| {
        address.checked_add(u64::from(delta)).is_some_and(|a|
            check(a, ByteSource { offset: start.offset + delta, ..start }))
    })
}
// A resident page has one mapping and permission set for every
// operand width. All mapping edits clear this small translation cache.
const TRANSLATIONS: usize = 8;

#[derive(Clone, Copy)]
struct Translation {
    page: u64,
    frame: u32,
    mapping: u32,
    permissions: u8,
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

/// A complete page identity, independent of the time it was checked.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ExecutePage {
    page: u64,
    frame: u32,
    mapping: u32,
}

impl ExecutePage {
    pub(crate) fn of(address: u64, source: ByteSource, len: u16) -> Option<Self> {
        if address as usize % PAGE != usize::from(source.offset)
            || usize::from(source.offset) + usize::from(len) > PAGE
        {
            return None;
        }
        Some(Self { page: address / PAGE as u64, frame: source.frame, mapping: source.mapping })
    }

    pub(crate) fn source(self, offset: u16) -> ByteSource {
        ByteSource { frame: self.frame, mapping: self.mapping, offset }
    }

    pub(crate) fn permitted(self, memory: &Memory) -> bool {
        memory.authorized(self.page * PAGE as u64, self.source(0))
    }
}

#[derive(Default)]
pub struct Memory {
    execution_clock: Option<ExecutionClock>,
    word_pages: Option<WordPages>,
    // Only a committed refetch can populate this entry.
    fetched_page: Option<(u64, ExecutePage)>,
    frames: Vec<Frame>,
    allocations: Vec<Allocation>,
    free_allocations: BTreeMap<usize, Vec<usize>>,
    next_range: u64,
    free: Vec<u32>,
    maps: Rc<RefCell<PageTable>>,
    translations: [Cell<Option<Translation>>; TRANSLATIONS],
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
            execution_clock: source.execution_clock(),
            word_pages: source.word_pages(),
            external: Some(source),
            ..Self::default()
        }
    }
    // Only the resident single-owner RAM has unobservable reads. A connected
    // address hook or an external reader can observe even repeated equal EAs.
    pub(crate) fn local_read_scope(&self) -> bool {
        self.external.is_none() && self.lookup_slot.is_none()
    }
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn word_pages(&self) -> Option<&WordPages> {
        self.word_pages.as_ref()
    }
    pub(crate) fn has_word_pages(&self) -> bool {
        self.word_pages.is_some()
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn word_view(&self, epoch: u64) -> pages::WordView {
        self.word_pages.as_ref().map_or_else(Default::default, |p| p.view(epoch))
    }
    pub fn is_external(&self) -> bool {
        self.external.is_some()
    }
    // Only the shared clock guarantees that the low bits are reversible.
    // Keep an external owner's opaque epoch whole.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn execution_identity(&self, epoch: u64) -> (u64, u64) {
        if self.execution_clock.is_some() { (epoch & !3, epoch & 3) } else { (epoch, 0) }
    }
    #[inline]
    pub fn code_epoch(&self) -> u64 {
        if let Some(clock) = &self.execution_clock {
            return clock.get();
        }
        self.external.as_ref().map_or(0, |m| m.epoch())
    }
    pub(crate) fn uniform_fetch_page(&self) -> bool {
        self.external.as_ref().is_some_and(|m| m.uniform_fetch_page())
    }
    pub(crate) fn fetched(&self, epoch: u64, address: u64, start: ByteSource, len: u16) -> bool {
        self.fetched_page.is_some_and(|(seen, page)| {
            seen == epoch && ExecutePage::of(address, start, len) == Some(page)
        })
    }

    pub(crate) fn refetch(&mut self, epoch: u64, address: u64, start: ByteSource, len: u16) -> bool {
        let Some(owner) = &self.external else { return true };
        if self.fetched(epoch, address, start, len) {
            return true;
        }
        // A miss can change the epoch during a multi-run placement.
        // Do not reuse the old page in any later run of the same walk.
        self.fetched_page = None;
        if !owner.refetch_run(address, start, len) {
            return false;
        }
        // A page walk may itself write to a watched page.
        if owner.uniform_fetch_page() && self.code_epoch() == epoch {
            self.fetched_page = ExecutePage::of(address, start, len).map(|page| (epoch, page));
        }
        true
    }
    pub(crate) fn authorized_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        self.external.as_ref().is_none_or(|m| m.authorized_run(address, start, len))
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
            return m.check(address, length, access);
        }
        self.check_local(address, length, access).map_err(|(_, fault)| fault)
    }

    // Permission checks need no backing or logical range. Stop at the
    // same first denied byte, including a request wrapping past u64::MAX.
    fn check_local(&self, address: u64, length: usize, access: u8) -> Result<(), (usize, Fault)> {
        if length == 0 { return Ok(()); }
        if length <= PAGE - (address as usize & (PAGE - 1)) {
            return self.source(address, access).map(|_| ()).map_err(|e| (0, e));
        }
        let maps = self.maps.borrow();
        let page = address >> 12;
        let limit = maps.permitted_end(page, access);
        let done = if limit == page { 0 } else { run_bytes(address, limit, length) };
        if done == length { return Ok(()); }
        let at = address.checked_add(done as u64);
        let present = at.is_some_and(|a| maps.contains_key(&(a >> 12)));
        Err((done, Fault { address: at.unwrap_or(address), access, present }))
    }

    /// Resolve each unchanged run once. A caller needing actual pages
    /// still observes every identity and every watch in guest order.
    fn visit_runs(
        &self, address: u64, length: usize, access: u8,
        mut visit: impl FnMut(ByteSource, usize, usize),
    ) -> Result<(), (usize, Fault)> {
        let mut done = 0;
        while done < length {
            let at = address.checked_add(done as u64)
                .ok_or((done, Fault { address, access, present: false }))?;
            let remaining = length - done;
            let (source, n) = if remaining <= PAGE - (at as usize & (PAGE - 1)) {
                (self.source(at, access).map_err(|e| (done, e))?, remaining)
            } else {
                let maps = self.maps.borrow();
                let (m, through) = maps.run(at >> 12, access)
                    .ok_or((done, Fault { address: at, access, present: false }))?;
                if m.permissions & access != access {
                    return Err((done, Fault { address: at, access, present: true }));
                }
                let source = ByteSource { frame: m.frame.slot, mapping: m.id, offset: (at & 4095) as u16 };
                (source, run_bytes(at, through, remaining))
            };
            visit(source, done, n);
            done += n;
        }
        Ok(())
    }

    fn run_slice(&self, source: ByteSource, n: usize) -> &[u8] {
        let frame = &self.frames[source.frame as usize];
        let start = frame.offset + usize::from(source.offset);
        let end = start + n;
        &self.allocations[frame.allocation].read(end.next_multiple_of(PAGE))[start..end]
    }

    fn frame_bytes(&self, slot: u32) -> &[u8] {
        let frame = &self.frames[slot as usize];
        &self.allocations[frame.allocation].read(frame.offset + PAGE)[frame.offset..]
    }
    #[inline]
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
            && self.maps.borrow().can_install(base >> 12, end >> 12);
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
        let pages = (length / PAGE as u64) as usize;
        let lo = base >> 12;
        let affine = pages > 1 && self.free.is_empty()
            && self.maps.borrow().can_install(lo, lo + pages as u64);
        let single;
        let many;
        let frames: &[FrameHandle] = if pages == 1 {
            let allocation = self.allocation(PAGE);
            single = [self.frame(allocation, 0)];
            &single
        } else {
            many = self.new_load_run(pages, false);
            &many
        };
        let allocation = self.frames[frames[0].slot as usize].allocation;
        self.allocations[allocation].reserved = growable;
        self.install_load_extent(lo, frames, permissions, std::slice::from_ref(&range), index, affine)
            .map_err(|_| ())?;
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
                self.map_ranges(address, frame, READ | WRITE, std::slice::from_ref(&region.range), index)
                    .map_err(|_| ())?;
            }
        } else {
            self.unmap_range(base + length, base + region.length, index);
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
        self.translations = Default::default();
        self.lookups.set(None);
        self.maps.borrow_mut().install_initial_extent(InitialExtent {
            lo, hi, first, mapping, offset, allocation,
            base: self.allocations[allocation].base.clone(),
            ranges: ranges.to_vec(), retired: RetiredPages::new(lo, frames.len()),
        }, permissions);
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
            self.map_ranges(page << 12, frame, permissions, ranges, index)?;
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
        self.install_load_extent(lo, frames, permissions, &[], &mut SpanIndex::new(crate::execution::runtime::Engine::SPAN_CAPACITY), true)
            .expect("test layout");
    }

    pub fn map(
        &mut self,
        address: u64,
        frame: FrameHandle,
        permissions: u8,
        index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        self.map_ranges(address, frame, permissions, &[], index)
    }

    fn map_ranges(
        &mut self, address: u64, frame: FrameHandle, permissions: u8,
        ranges: &[Rc<LogicalRange>], index: &mut SpanIndex,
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
        self.translations = Default::default();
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
                id,
                base: self.allocations[self.frames[frame.slot as usize].allocation]
                    .base
                    .clone(),
                offset: self.frames[frame.slot as usize].offset,
                allocation: self.frames[frame.slot as usize].allocation,
                ranges: ranges.to_vec(),
            },
            permissions,
        );
        Ok(())
    }
    pub fn unmap(&mut self, address: u64, index: &mut SpanIndex) {
        self.translations = Default::default();
        self.lookups.set(None);
        let mapping = self.maps.borrow_mut().remove(&(address >> 12));
        if let Some((id, frame)) = mapping {
            index.remap(id);
            self.release(frame);
        }
    }
    pub(crate) fn overlaps(&self, start: u64, end: u64) -> bool {
        self.maps.borrow().overlaps(start >> 12, end >> 12)
    }

    #[cfg(test)]
    pub(crate) fn covers(&self, start: u64, end: u64) -> bool {
        self.maps.borrow().covers(start >> 12, end >> 12)
    }

    pub(crate) fn vacant(&self, start: u64, length: u64, limit: u64) -> Option<u64> {
        self.maps.borrow().vacant(start >> 12, length >> 12, limit >> 12).map(|p| p << 12)
    }

    pub(crate) fn unmap_range(&mut self, start: u64, end: u64, index: &mut SpanIndex) {
        let mut page = start >> 12;
        while page < end >> 12 {
            let Some((lo, hi)) = self.maps.borrow().next_mapped(page) else { break };
            if lo >= end >> 12 { break; }
            for p in lo..hi.min(end >> 12) { self.unmap(p << 12, index); }
            page = hi;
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
        self.protect_pages(address >> 12, (address >> 12) + 1, permissions, index)
    }

    /// Change the rights of an entire covered interval atomically. A
    /// successful call revokes leases even when the mask is unchanged.
    pub(crate) fn protect_pages(
        &mut self, lo: u64, hi: u64, permissions: u8, index: &mut SpanIndex,
    ) -> Result<(), &'static str> {
        if lo >= hi || permissions & !7 != 0 { return Err("invalid mapping"); }
        let mut maps = self.maps.borrow_mut();
        if !maps.covers(lo, hi) { return Err("unmapped page"); }
        self.lookups.set(None);
        self.translations = Default::default();
        let mut page = lo;
        while page < hi && index.has_mapping_watches() {
            let (id, end) = maps.mapping_run(page);
            let next = end.min(hi);
            index.remap_run(id, (next - page) as u32);
            page = next;
        }
        index.advance_unobserved_writes(hi - page);
        maps.set_rights(lo, hi, permissions);
        Ok(())
    }

    pub(crate) fn frame_work(&self) -> FrameWork {
        self.frame_work
    }
    pub fn resident_frames(&self) -> usize {
        self.frames.len()
    }
    #[inline]
    fn source(&self, address: u64, access: u8) -> Result<ByteSource, Fault> {
        let page = address >> 12;
        let slot = &self.translations[page as usize % TRANSLATIONS];
        let t = match slot.get() {
            Some(t) if t.page == page => t,
            _ => self.translate(address, access, slot)?,
        };
        if t.permissions & access != access {
            return Err(Fault { address, access, present: true });
        }
        Ok(ByteSource { frame: t.frame, mapping: t.mapping, offset: (address & 4095) as u16 })
    }

    #[inline(never)]
    fn translate(
        &self, address: u64, access: u8, slot: &Cell<Option<Translation>>,
    ) -> Result<Translation, Fault> {
        let page = address >> 12;
        let maps = self.maps.borrow();
        let m = maps.view(page).ok_or(Fault { address, access, present: false })?;
        let t = Translation { page, frame: m.frame.slot, mapping: m.id, permissions: m.permissions };
        slot.set(Some(t));
        Ok(t)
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
        let frame = &self.frames[source.frame as usize];
        let first = frame.offset + source.offset as usize;
        let allocation = &self.allocations[frame.allocation];
        // A scalar read of a deferred zero suffix needs no materialization.
        if first >= allocation.base.initialized() {
            return 0;
        }
        load_word(&allocation.read(first + length)[first..])
    }
    fn write_span(&mut self, span: ResolvedSpan, length: usize, value: u64, index: &mut SpanIndex) {
        let first_length = length.min(PAGE - span.source.offset as usize);
        index.write(span.source.frame, span.source.offset, first_length);
        if let Some(last) = span.last {
            index.write(last.frame, 0, length - first_length);
        }
        let frame = &self.frames[span.source.frame as usize];
        let first = frame.offset + span.source.offset as usize;
        store_word(&mut self.allocations[frame.allocation].write(first + length)[first..], value);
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
    pub(crate) fn fetch_prefix(&self, address: u64, dst: &mut [u8]) -> Result<(ByteSource, usize), Fault> {
        if let Some(owner) = &self.external {
            return owner.fetch_prefix(address, dst);
        }
        let src = self.source(address, EXECUTE)?;
        let data = &self.frame_bytes(src.frame)[usize::from(src.offset)..];
        let n = dst.len().min(data.len());
        dst[..n].copy_from_slice(&data[..n]);
        Ok((src, n))
    }

    // Borrowed page data cannot outlive an external owner's callback.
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

    /// Validate both permissions before an observable external read.
    pub(crate) fn read_for_update(&self, address: u64, length: usize) -> Result<u64, Fault> {
        if self.is_external() {
            self.check(address, length, READ)?;
            self.check(address, length, WRITE)?;
        }
        self.read(address, length)
    }

    #[inline]
    pub fn read(&self, address: u64, length: usize) -> Result<u64, Fault> {
        assert!(length <= 8);
        let Some(owner) = &self.external else {
            return self.read_local(address, length);
        };
        match &self.word_pages {
            Some(pages) => pages.0.borrow_mut().read_word(address, length),
            None => owner.read_word(address, length),
        }
    }

    fn read_local(&self, address: u64, length: usize) -> Result<u64, Fault> {
        if let Some(span) = self.host_span(address, length, READ)? {
            return Ok(self.read_span(span.source, length));
        }
        // Each resident page has a single permission and frame. A hook or
        // external provider may grant less and must resolve the operand first.
        if length != 0 && length <= PAGE - (address as usize & (PAGE - 1)) {
            return Ok(self.read_span(self.source(address, READ)?, length));
        }
        let mut bytes = [0; 8];
        self.read_into(address, &mut bytes[..length])?;
        Ok(u64::from_le_bytes(bytes))
    }
    #[inline]
    pub fn write(
        &mut self, address: u64, length: usize, value: u64, index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        assert!(length <= 8);
        let Some(owner) = &self.external else {
            return self.write_local(address, length, value, index);
        };
        match &self.word_pages {
            Some(pages) => pages.0.borrow_mut().write_word(address, length, value),
            None => owner.write_word(address, length, value),
        }
    }

    fn write_local(
        &mut self, address: u64, length: usize, value: u64, index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        if let Some(span) = self.host_span(address, length, WRITE)? {
            self.write_span(span, length, value, index);
            return Ok(());
        }
        if length != 0 && length <= PAGE - (address as usize & (PAGE - 1)) {
            let source = self.source(address, WRITE)?;
            store_word(self.run_destination(source, length, index), value);
            return Ok(());
        }
        self.write_bytes(address, &value.to_le_bytes()[..length], index)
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

    pub(crate) fn read_vector(&self, address: u64) -> Result<[u8; 16], Fault> {
        self.block(address)
    }

    pub(crate) fn write_vector(
        &mut self, address: u64, bytes: &[u8; 16], index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        self.write_block(address, bytes, index)
    }

    fn read_into(&self, address: u64, out: &mut [u8]) -> Result<(), Fault> {
        if let Some(m) = &self.external {
            return m.read(address, out);
        }
        self.visit_runs(address, out.len(), READ, |source, done, n| {
            out[done..done + n].copy_from_slice(self.run_slice(source, n));
        }).map_err(|(_, fault)| fault)
    }

    pub fn block<const N: usize>(&self, address: u64) -> Result<[u8; N], Fault> {
        let mut result = [0; N];
        self.read_into(address, &mut result)?;
        Ok(result)
    }
    pub fn write_block<const N: usize>(
        &mut self, address: u64, bytes: &[u8; N], index: &mut SpanIndex,
    ) -> Result<(), Fault> {
        self.write_bytes(address, bytes, index)
    }

    // A single interval walk visits classes in first-overlap order.
    // No callback can observe an intermediate byte of this resident store.
    #[inline]
    fn run_destination(&mut self, source: ByteSource, length: usize, index: &mut SpanIndex) -> &mut [u8] {
        index.write_run(source, length);
        let frame = &self.frames[source.frame as usize];
        let start = frame.offset + usize::from(source.offset);
        // A write through an alias still materializes its complete final page.
        let end = start + length;
        &mut self.allocations[frame.allocation].write(end.next_multiple_of(PAGE))[start..end]
    }

    fn write_run_bytes(&mut self, source: ByteSource, bytes: &[u8], index: &mut SpanIndex) {
        self.run_destination(source, bytes.len(), index).copy_from_slice(bytes);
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
            self.write_run_bytes(source, &record[done..done + n], index);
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
            self.write_run_bytes(src, &bytes[done..done + n], index);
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
        // Authorize before committing any byte. Scalar and vector stores
        // need at most two runs and do not allocate a temporary vector.
        let mut chunks = crate::support::inline_storage::InlineBuf::<_, 2>::default();
        self.visit_runs(address, bytes.len(), WRITE, |source, start, n| {
            chunks.push((source, start, n));
        }).map_err(|(_, fault)| fault)?;
        for &(source, start, n) in chunks.iter() {
            self.write_run_bytes(source, &bytes[start..start + n], index);
        }
        Ok(())
    }
    /// Length of the accessible prefix, clipped at the first failed permission.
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
        match self.check_local(address, length, access) {
            Ok(()) => length,
            Err((done, _)) => done,
        }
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
        self.visit_runs(address, length, READ, |source, _, n| {
            result.extend_from_slice(self.run_slice(source, n));
        }).map_err(|(_, fault)| fault)?;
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
