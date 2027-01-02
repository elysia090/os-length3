//! A local mapping grants access within a page. An external owner defines
//! its own access granularity and reports changes through its execution epoch.
use crate::mem::index::{ByteSource, SpanIndex};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};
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
pub use repeated::{Fold, Transfer, Progress};
mod ticket;
mod access;
mod external;
mod map;
mod fork;
pub use external::*;
use page_table::PageTable;
pub const PAGE: usize = 4096;
pub(crate) const PAGE_SHIFT: u32 = PAGE.trailing_zeros();
const _: () = assert!(PAGE.is_power_of_two());
// Use page differences so a valid span ending at 2^64 need not form
// its exclusive byte address. Every run fits one backing allocation.
fn run_bytes(at: u64, end_page: u64, limit: usize) -> usize {
    (((end_page - (at >> PAGE_SHIFT)) * PAGE as u64 - (at % PAGE as u64)).min(limit as u64)) as usize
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
/// An x86 page table has no write-only or execute-only entry: a page that
/// grants either can also be read.
pub(crate) fn page_rights(asked: u8) -> u8 {
    if asked & !READ == 0 { asked } else { asked | READ }
}
/// The first canonical address of the upper (kernel) half.
pub(crate) const UPPER_HALF: u64 = 0xffff_8000_0000_0000;
/// A watch mark only: the walk translated an upper-half address.
pub(crate) const UPPER: u8 = 8;
/// A watch mark only: the entry was read from a top-level table.
pub(crate) const ROOT: u8 = 16;
/// A watch mark only: the entry was read below the top level.
pub(crate) const NESTED: u8 = 32;

/// The part of a watch mark that a store can still matter to. An
/// upper-half entry read only as a top-level entry of a table other than
/// the active root reaches no current translation or proof: every root
/// load compares the incoming upper half and watches it again.
pub(crate) fn live_mark(mark: u8, active_root: bool) -> u8 {
    if !active_root && mark & (ROOT | UPPER | NESTED) == ROOT | UPPER { 0 } else { mark }
}
pub use crate::arch::x86::fetch::{EXECUTE, Fault};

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
#[derive(Clone)]
struct Frame {
    allocation: usize,
    offset: usize,
    generation: u32,
    aliases: u32,
    live: bool,
}
#[derive(Clone)]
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
struct LookupRequest {
    address: u64,
    length: usize,
    access: u8,
    resolved: Option<ResolvedSpan>,
}
#[derive(Clone, Default)]
pub(crate) struct AddressView {
    maps: Weak<RefCell<PageTable>>,
    lookups: Rc<Cell<Option<LookupRequest>>>,
}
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
pub(crate) struct CodeOwner(Weak<RefCell<PageTable>>);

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
    grants: RefCell<pages::ProcessGrants>,
    lookups: Rc<Cell<Option<LookupRequest>>>,
    lookup_slot: Option<u32>,
    next_mapping: u32,
    /// An executable page was mapped, unmapped or given other rights.
    retext: bool,
    /// The program's read-only runs, and whether any page of them has been
    /// mapped, unmapped or given other rights since.
    program: Rc<[(u64, u64)]>,
    altered: bool,
    frame_work: FrameWork,
    external: Option<Box<dyn ExternalMemory>>,
}
impl Memory {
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
    pub(crate) fn word_pages(&self) -> Option<&WordPages> {
        self.word_pages.as_ref()
    }
    pub(crate) fn has_word_pages(&self) -> bool {
        self.word_pages.is_some()
    }
    pub(crate) fn word_view(&self, epoch: u64, index: &SpanIndex) -> pages::WordView {
        match &self.word_pages {
            Some(pages) => pages.view(epoch),
            None if self.local_read_scope() => self.grants.borrow_mut().view(index.watch_epoch()),
            None => Default::default(),
        }
    }
    pub fn is_external(&self) -> bool {
        self.external.is_some()
    }
    // Only the shared clock guarantees that the low bits are reversible.
    // Keep an external owner's opaque epoch whole.
    #[inline]
    pub(crate) fn execution_identity(&self, epoch: u64, upper: bool) -> (u64, u64) {
        match &self.execution_clock {
            // Code wholly in the upper half sees the same translations under
            // every root whose upper half matches; only privilege remains.
            Some(clock) if upper => (clock.upper(), epoch & 1),
            Some(_) => (epoch & !3, epoch & 3),
            None => (epoch, 0),
        }
    }
    #[inline]
    pub fn code_epoch(&self) -> u64 {
        if let Some(clock) = &self.execution_clock {
            return clock.get();
        }
        self.external.as_ref().map_or(0, |m| m.epoch())
    }
    /// The generation a fetch at `pc` depends on, tagged by half. Code in
    /// the upper half keeps its fetches across a change of the lower one.
    /// An instruction long enough to wrap to address 0 depends on both.
    #[inline]
    pub(crate) fn fetch_epoch(&self, pc: u64) -> u64 {
        match &self.execution_clock {
            Some(clock) if (UPPER_HALF..=u64::MAX - 15).contains(&pc) =>
                1 << 63 | clock.upper() << 1 | clock.get() & 1,
            _ => self.code_epoch(),
        }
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
        if owner.uniform_fetch_page() && self.fetch_epoch(address) == epoch {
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
    /// A cell of ordinary memory within one page: readable, writable when
    /// `write`, and with no watch, device or code there. Its accesses
    /// change nothing but its own bytes, so a later access may replace
    /// several earlier ones. The answer names the cell's physical place,
    /// the same for every virtual address that aliases it.
    pub(crate) fn plain_cell(&self, address: u64, length: usize, write: bool) -> Option<u64> {
        let offset = address as usize & (PAGE - 1);
        if length == 0 || length > PAGE - offset { return None; }
        let execute = crate::arch::x86::fetch::EXECUTE;
        let frame = match (&self.external, self.word_pages()) {
            (None, _) => {
                let read = self.source(address, READ).ok()?;
                if write && (self.source(address, WRITE).ok()?.frame != read.frame
                    || self.check_local(address, length, execute).is_ok()) { return None; }
                read.frame as usize
            }
            (Some(_), Some(pages)) => {
                let pages = pages.0.borrow();
                let read = pages.plain_page(address, READ)?;
                if write && pages.plain_page(address, WRITE)? != read { return None; }
                read
            }
            _ => return None,
        };
        Some((frame * PAGE + offset) as u64)
    }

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

}

#[cfg(test)]
#[path = "../../test/unit/mem/address.rs"]
mod address_tests;

#[cfg(test)]
#[path = "../../test/unit/mem/two_level_map.rs"]
mod two_level_map_tests;
#[cfg(test)]
#[path = "../../test/unit/mem/file_prefix.rs"]
mod file_prefix_tests;

#[cfg(test)]
#[path = "../../test/unit/mem/initial_extent.rs"]
mod initial_extent_tests;

#[cfg(test)]
#[path = "../../test/unit/mem/scalar.rs"]
mod scalar_tests;

#[cfg(test)]
#[path = "../../test/unit/mem/vector.rs"]
mod vector_tests;

#[cfg(test)]
#[path = "../../test/unit/mem/uname.rs"]
mod uname_tests;


/// Wrapping sum of the little-endian words of `bytes`.
#[cfg(not(target_arch = "wasm32"))]
unsafe fn sum_wasm_words(bytes: &[u8]) -> u64 {
    bytes.as_chunks::<8>().0.iter().fold(0, |sum, word| sum.wrapping_add(u64::from_le_bytes(*word)))
}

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
