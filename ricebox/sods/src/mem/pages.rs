//! One physical store and one set of committed translations. The owner
//! supplies the walk on a miss. A hit needs neither an indirect call nor
//! a pointer into a page that might outlive its borrow.
use super::{EXECUTE, ExecutionClock, Fault, PAGE, READ, WRITE, load_word, store_word};
use std::{cell::RefCell, rc::Rc};

#[repr(C)]
#[derive(Default)]
pub(crate) struct Page<Table = Option<Box<[u8; PAGE / 8]>>> {
    // Only generated code consumes the address. The span owns the bytes
    // and never moves them. Until then the address is the zero frame's.
    data: u32,
    // A byte of observed access classes per 8-byte page-table entry.
    // Allocated only on pages used for translation.
    table: Table,
    pub(crate) code: bool,
    // Why generated code may not store here yet: CLEAN, UNBACKED or both.
    hold: u8,
    watched: u16,
    pub(crate) version: u32,
    lines: u64,
    // Candidate groups of write grants. A stale bit only costs a probe.
    aliases: u64,
}

impl Page {
    fn mask(offset: usize, n: usize) -> u64 {
        debug_assert!(n > 0 && offset + n <= PAGE);
        // One bitmap word covers the complete physical page.
        const LINE_BYTES: usize = PAGE / u64::BITS as usize;
        let first = offset / LINE_BYTES;
        let last = (offset + n - 1) / LINE_BYTES;
        (u64::MAX << first) & (u64::MAX >> (u64::BITS as usize - 1 - last))
    }

    pub(crate) fn overlaps(&self, offset: usize, n: usize) -> bool {
        self.code && self.lines & Self::mask(offset, n) != 0
    }

    pub(crate) fn invalidate_code(&mut self) {
        self.code = false;
        self.lines = 0;
        self.version = self.version.wrapping_add(1);
    }

    // A page can be recycled as ordinary RAM. Keep the allocation and
    // count nonempty masks, including when one PTE has several readers.
    pub(crate) fn watch(&mut self, offset: usize, access: u8) {
        let masks = self.table.get_or_insert_with(|| Box::new([0; PAGE / 8]));
        let mask = &mut masks[offset / 8];
        self.watched += u16::from(*mask == 0);
        *mask |= access;
    }

    pub(crate) fn watches(&self) -> Option<&[u8; PAGE / 8]> {
        if self.watched == 0 { None } else { self.table.as_deref() }
    }

    /// Which marks the store took, and which of them still matter.
    fn consume(&mut self, offset: usize, n: usize, active_root: bool) -> (u8, u8) {
        let Some(table) = &mut self.table else { return (0, 0) };
        let (mut taken, mut touched) = (0, 0);
        for entry in &mut table[offset / 8..=(offset + n - 1) / 8] {
            self.watched -= u16::from(*entry != 0);
            taken |= *entry;
            touched |= super::live_mark(std::mem::take(entry), active_root);
        }
        (taken, touched)
    }
}

// A first write commits sixteen consecutive guest frames. Pack these
// banks in arrival order, so a distant write never fills a physical hole.
// A published frame stays put. Grow by adding a new span, never by
// reallocating a live one. Grow by 1/8 to bound unused capacity and
// keep the number of allocations logarithmic in committed banks.
const BANK: usize = 65536 / PAGE;
type Frame = [u8; PAGE];

// Every page without a bank reads this frame. A checkpoint wants the
// contents saved before the next store; a missing bank must be allocated.
static ZERO: Frame = [0; PAGE];
const CLEAN: u8 = 1;
const UNBACKED: u8 = 2;

#[derive(Clone, Copy)]
struct Location {
    span: usize,
    start: usize,
}

// One candidate per virtual page residue and permission. Empty entries
// have a page number that cannot select them, even at address zero.
pub(crate) const STREAMS: usize = 256;
pub(crate) const STRIDE: u32 = core::mem::size_of::<Grant>() as u32;
pub(crate) const WORD_BIAS: u32 = core::mem::offset_of!(Grant, bias) as u32;
pub(crate) const WORD_PAGES: u32 = core::mem::offset_of!(Grant, base) as u32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
struct Grant {
    base: u64,
    bias: u32,
    pfn: u32,
}

#[repr(C)]
struct Grants {
    read: [Grant; STREAMS],
    write: [Grant; STREAMS],
    // Bit i records that line i has been filled since its last revocation,
    // for each half of the address space and each bank. Single-page
    // invalidation may leave the bit set. It cannot hide a fill.
    filled: [[u64; 2]; 2],
}

pub(crate) const FILLED: u32 = core::mem::offset_of!(Grants, filled) as u32;
pub(crate) const LINE: usize = STREAMS / u64::BITS as usize;
const _: () = assert!(STREAMS == u64::BITS as usize * LINE && LINE.is_power_of_two() && READ == 1 && WRITE == 2);

impl Grants {
    const CLEAR: [Grant; STREAMS] = {
        let mut bank = [Grant { base: 0, bias: 0, pfn: u32::MAX }; STREAMS];
        bank[0].base = PAGE as u64;
        bank
    };
    const EMPTY: Self = Self { read: Self::CLEAR, write: Self::CLEAR, filled: [[0; 2]; 2] };

    fn clear(bank: &mut [Grant; STREAMS], filled: &mut u64) {
        let mut bits = std::mem::take(filled);
        while bits != 0 {
            let start = bits.trailing_zeros() as usize * LINE;
            bits &= bits - 1;
            bank[start..start + LINE].copy_from_slice(&Self::CLEAR[start..start + LINE]);
        }
    }

    fn revoke(&mut self) {
        self.revoke_reads();
        self.revoke_writes();
    }

    fn revoke_reads(&mut self) {
        for half in &mut self.filled { Self::clear(&mut self.read, &mut half[0]); }
    }

    fn revoke_writes(&mut self) {
        for half in &mut self.filled { Self::clear(&mut self.write, &mut half[1]); }
    }

    /// Grants on lower-half addresses only. A line can hold both halves.
    fn revoke_lower(&mut self) {
        let [lower, _] = &mut self.filled;
        for (bank, filled) in [&mut self.read, &mut self.write].into_iter().zip(lower) {
            let mut bits = std::mem::take(filled);
            while bits != 0 {
                let start = bits.trailing_zeros() as usize * LINE;
                bits &= bits - 1;
                for i in start..start + LINE {
                    if bank[i].base >> 63 == 0 { bank[i] = Self::CLEAR[i]; }
                }
            }
        }
    }

    fn protect(&mut self, pfn: usize, aliases: u64) {
        let mut bits = aliases & (self.filled[0][1] | self.filled[1][1]);
        while bits != 0 {
            let start = bits.trailing_zeros() as usize * LINE;
            bits &= bits - 1;
            for i in start..start + LINE {
                if self.write[i].pfn == pfn as u32 { self.write[i] = Self::CLEAR[i]; }
            }
        }
    }

    fn revoke_page(&mut self, va: u64) {
        let base = va & !(PAGE as u64 - 1);
        let i = (base as usize / PAGE) & (STREAMS - 1);
        for grant in [&mut self.read[i], &mut self.write[i]] {
            if grant.base == base { *grant = Self::CLEAR[i]; }
        }
    }
}

/// The grants of ring 0 and of user mode, for each of the two recent
/// roots. A switch of privilege or root selects another table and leaves
/// the rest intact: none can satisfy an access of another. Every change
/// of a page or a translation reaches all of them, because the entries
/// behind a parked table stay watched.
struct Rings {
    tables: [[Grants; 2]; 2],
    active: usize,
}

impl Rings {
    fn all(&mut self) -> impl Iterator<Item = &mut Grants> { self.tables.iter_mut().flatten() }
    fn revoke(&mut self) { for g in self.all() { g.revoke(); } }
    fn revoke_reads(&mut self) { for g in self.all() { g.revoke_reads(); } }
    fn revoke_writes(&mut self) { for g in self.all() { g.revoke_writes(); } }
    fn revoke_lower(&mut self) { for g in self.all() { g.revoke_lower(); } }
    fn revoke_page(&mut self, va: u64) { for g in self.all() { g.revoke_page(va); } }
    /// Select the parked tables. They keep their lower half only if they
    /// belong to the incoming root.
    fn switch_root(&mut self, returning: bool) {
        self.active ^= 1;
        if !returning { for g in &mut self.tables[self.active] { g.revoke_lower(); } }
    }
    fn protect(&mut self, pfn: usize, page: &mut Page) {
        let aliases = std::mem::take(&mut page.aliases);
        for g in self.all() { g.protect(pfn, aliases); }
    }
}

pub(crate) struct Pages {
    grants: Rings,
    // Top-level tables whose upper halves are equal except for accessed
    // bits. Each of those entries is watched: a store to one empties this.
    alike: Vec<usize>,
    pub(crate) state: Vec<Page>,
    banks: Vec<Option<Location>>,
    spans: Vec<Vec<Frame>>,
    committed: usize,
    // What a frame held at the checkpoint does not change, so the first
    // write of the first request copies it for all later ones. A frame
    // that was all zero, as unused memory is, needs no copy.
    undo: Vec<Saved>,
    // Every frame written since the last rollback, once.
    dirty: Vec<u32>,
}

#[derive(Clone, Default)]
enum Saved {
    #[default]
    No,
    Zero,
    Bytes(Box<Frame>),
}

impl Pages {
    fn new(n: usize) -> Self {
        Self {
            grants: Rings { tables: [const { [Grants::EMPTY; 2] }; 2], active: 0 },
            alike: Vec::new(),
            state: (0..n).map(|_| Page { data: ZERO.as_ptr() as u32, hold: UNBACKED, ..Page::default() }).collect(),
            banks: vec![None; n.div_ceil(BANK)],
            spans: Vec::new(),
            committed: 0,
            undo: Vec::new(),
            dirty: Vec::new(),
        }
    }

    #[inline]
    fn location(&self, i: usize) -> Option<(usize, usize)> {
        let at = self.banks[i / BANK]?;
        Some((at.span, at.start + i % BANK))
    }

    #[inline]
    pub(crate) fn data(&self, i: usize) -> &[u8] {
        let Some((span, at)) = self.location(i) else { return &ZERO; };
        &self.spans[span][at]
    }

    pub(crate) fn table(&mut self, i: usize) -> Option<(&mut Page, &mut Frame)> {
        let page = self.state.get_mut(i)?;
        let loc = self.banks[i / BANK]?;
        if page.watched == 0 { self.grants.protect(i, page); }
        Some((page, &mut self.spans[loc.span][loc.start + i % BANK]))
    }

    /// Whether two top-level tables map the upper half alike. The answer
    /// is a walk like any other: it holds until a watched cell changes.
    pub(crate) fn upper_alike(&mut self, old: usize, root: usize) -> bool {
        let known = self.alike.contains(&old);
        if known && self.alike.contains(&root) { return true; }
        if self.data(old)[PAGE / 2..] != self.data(root)[PAGE / 2..] { return false; }
        if !known || self.alike.len() == 8 { self.alike.clear(); }
        for i in [old, root] {
            if self.alike.contains(&i) { continue; }
            self.watch_upper_half(i);
            self.alike.push(i);
        }
        true
    }

    pub(crate) fn watch_upper_half(&mut self, root: usize) {
        let page = &mut self.state[root];
        // As in a walk: a write grant given before the first watch would
        // hide every later store to this table, whatever it is reused for.
        if page.watched == 0 { self.grants.protect(root, page); }
        for offset in (PAGE / 2..PAGE).step_by(8) {
            page.watch(offset, super::EXECUTE | super::UPPER | super::ROOT);
        }
    }

    pub(crate) fn mark_code(&mut self, i: usize, offset: usize, n: usize) -> u32 {
        let page = &mut self.state[i];
        if !page.code {
            self.grants.protect(i, page);
            page.code = true;
        }
        page.lines |= Page::mask(offset, n);
        page.version
    }

    // The only paths to mutable backing are a scalar/host store, a transfer
    // and an A/D update. Wasm may grant a store only after this first write.
    fn prepare_write(&mut self, i: usize) {
        if self.state[i].hold & CLEAN != 0 {
            if matches!(self.undo[i], Saved::No) {
                self.undo[i] = match self.location(i).map(|(span, at)| &self.spans[span][at]) {
                    Some(frame) if *frame != ZERO => Saved::Bytes(Box::new(*frame)),
                    _ => Saved::Zero,
                };
            }
            self.dirty.push(i as u32);
            self.state[i].hold &= !CLEAN;
        }
    }

    pub(crate) fn accessed(&mut self, i: usize, offset: usize, mask: u8, clock: &ExecutionClock) {
        self.writable(i)[offset] |= mask;
        if self.state[i].overlaps(offset, 1) {
            self.grants.revoke();
            self.state[i].invalidate_code();
            clock.advance();
        }
    }

    /// Later rollbacks return here. An earlier checkpoint is given up.
    pub(crate) fn checkpoint(&mut self) {
        self.dirty.clear();
        self.undo.clear();
        self.undo.resize(self.state.len(), Saved::No);
        self.grants.revoke_writes();
        for page in &mut self.state { page.hold |= CLEAN; }
    }

    /// Restore every frame written since the checkpoint. This is a store
    /// like any other to the proofs of the upper half: they read only
    /// watched entries, so they survive when all of those keep their value.
    /// Returns the number of frames and whether they did. The caller
    /// compares the top-level tables, retires lower-half proofs and drops
    /// every data translation.
    pub(crate) fn rollback(&mut self) -> (usize, bool) {
        self.grants.revoke();
        self.alike.clear();
        let mut kept = true;
        for i in self.dirty.iter().map(|&i| i as usize) {
            let bytes = if let Saved::Bytes(bytes) = &self.undo[i] { bytes } else { &ZERO };
            let (bank, at) = self.location(i).unwrap();
            let frame = &mut self.spans[bank][at];
            let page = &mut self.state[i];
            if page.code && frame[..] != bytes[..] {
                page.invalidate_code();
                kept = false;
            }
            // Only upper-half execution proofs outlive the rollback. A
            // recycled page-table frame may now contain ordinary data.
            if page.watched != 0 {
                page.watched = 0;
                for (at, mark) in page.table.as_mut().unwrap().iter_mut().enumerate() {
                    let entry = at * 8..at * 8 + 8;
                    if *mark & super::UPPER == 0 || *mark & super::EXECUTE == 0 {
                        *mark = 0;
                    } else if frame[entry.clone()] != bytes[entry] {
                        kept &= super::live_mark(*mark, false) == 0;
                        *mark = 0;
                    } else {
                        *mark &= !(super::READ | super::WRITE);
                        page.watched += 1;
                    }
                }
            }
            frame.copy_from_slice(&bytes[..]);
            page.hold |= CLEAN;
        }
        let count = self.dirty.len();
        self.dirty.clear();
        (count, kept)
    }

    /// After a rollback every saved frame equals the one in place. The next
    /// write of each copies it again.
    pub(crate) fn forget_copies(&mut self) {
        debug_assert!(self.dirty.is_empty());
        for saved in &mut self.undo {
            if let Saved::Bytes(bytes) = saved {
                bytes.fill(0);
                std::hint::black_box(bytes);
            }
            *saved = Saved::No;
        }
    }

    #[cold]
    fn allocate(&mut self, bank: usize) -> Location {
        if self.spans.last().is_none_or(|s| s.capacity() - s.len() < BANK) {
            let remaining = self.banks.len() - self.committed;
            let banks = self.committed.div_ceil(8).max(1).min(remaining);
            self.spans.push(Vec::with_capacity(banks * BANK));
        }
        self.committed += 1;
        let span = self.spans.len() - 1;
        let frames = &mut self.spans[span];
        let start = frames.len();
        // SAFETY: the bank is wholly in spare capacity, every byte of a
        // Frame accepts zero, and no pointer is published before the fill.
        // One contiguous fill leaves all earlier frame addresses stable.
        let spare = &mut frames.spare_capacity_mut()[..BANK];
        unsafe {
            spare.as_mut_ptr().write_bytes(0, BANK);
            frames.set_len(start + BANK);
        }
        for (page, frame) in self.state[bank * BANK..].iter_mut().zip(&frames[start..]) {
            page.data = frame.as_ptr() as u32;
            page.hold &= !UNBACKED;
        }
        // Loads of these pages went to the shared zero frame until now.
        self.grants.revoke_reads();
        let at = Location { span, start };
        self.banks[bank] = Some(at);
        at
    }

    #[inline]
    fn destination(&mut self, i: usize) -> (usize, usize) {
        self.prepare_write(i);
        let bank = i / BANK;
        let at = self.banks[bank].unwrap_or_else(|| self.allocate(bank));
        (at.span, at.start + i % BANK)
    }

    #[inline]
    fn writable(&mut self, i: usize) -> &mut Frame {
        let (span, at) = self.destination(i);
        &mut self.spans[span][at]
    }

    pub(crate) fn transfer(&mut self, request: super::Transfer, to: usize, src: Option<usize>) -> super::Progress {
        let Some(from) = src.filter(|&i| i != to) else {
            return request.write(self.writable(to), None);
        };
        let (a, dst) = self.destination(to);
        let Some((b, other)) = self.location(from) else {
            return request.write(&mut self.spans[a][dst], Some(&ZERO));
        };
        if a == b {
            let [dst, src] = self.spans[a].get_disjoint_mut([dst, other]).unwrap();
            request.write(dst, Some(src))
        } else {
            let [out, input] = self.spans.get_disjoint_mut([a, b]).unwrap();
            request.write(&mut out[dst], Some(&input[other]))
        }
    }
}

// Cache only committed translations, including the full access class.
// Translations depend on data and instruction walks. Execution rights
// depend only on instruction walks and observed code bytes.
// Each committed bank covers 4 MiB of consecutive 4 KiB pages for
// one access class. The two banks together occupy 48 KiB on wasm32.
pub(crate) const SLOTS: usize = 1024;
// Mix access classes before masking the slot. Odd multipliers permute
// the residues of a power-of-two table. The full tag decides a hit.
pub(crate) const SALT: usize = 13;
const _: () = assert!(SALT % 2 == 1 && SLOTS.is_power_of_two() && LARGE_SLOTS.is_power_of_two());
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Translation {
    epoch: u64,
    tag: u64,
    base: usize,
}

impl Translation {
    #[inline]
    fn key(va: u64, access: u8) -> (usize, u64) {
        let slot = ((va >> super::PAGE_SHIFT) as usize ^ (access as usize * SALT)) & (SLOTS - 1);
        // The low bits of a page base are free for the exact access class.
        let tag = (va & !(PAGE as u64 - 1)) | u64::from(access);
        (slot, tag)
    }

    // A stride of SLOTS pages aliases in the primary table. Keep the
    // displaced entry under the next group of page-number bits.
    #[inline]
    fn alternate(tag: u64) -> usize {
        ((tag >> super::PAGE_SHIFT) as usize ^ (tag >> (super::PAGE_SHIFT + SLOTS.trailing_zeros())) as usize
            ^ (tag >> 32) as usize ^ tag as usize) & (SLOTS - 1)
    }
}

pub(crate) const LARGE_PAGE: usize = 2 << 20;
pub(crate) const LARGE_SLOTS: usize = 64;

impl Translation {
    fn large(va: u64, access: u8) -> (usize, u64) {
        let page = va >> LARGE_PAGE.ilog2();
        let slot = (page as usize ^ (access as usize * SALT)) & (LARGE_SLOTS - 1);
        (slot, (page << LARGE_PAGE.ilog2()) | u64::from(access))
    }
}

pub(crate) trait PageWalk {
    // The second result certifies a complete aligned 2 MiB translation.
    // The data backing and the rights to store are still per 4 KiB frame.
    fn resolve(
        &self,
        pages: &mut Pages,
        clock: &ExecutionClock,
        va: u64,
        access: u8,
        commit: bool,
    ) -> Result<(usize, bool), Fault>;
    /// The physical page of the active top-level table, if any.
    fn root(&self) -> Option<usize> { None }
}

#[repr(C)]
pub(crate) struct Paged<W: ?Sized> {
    epoch: u64,
    translations: [Translation; SLOTS],
    displaced: [Translation; SLOTS],
    large: [Translation; LARGE_SLOTS],
    // Upper-half entries stamped at or after this epoch, with the current
    // privilege bit, are still live; a miss stamps them with the epoch.
    upper_since: u64,
    pub(crate) pages: Pages,
    pub(crate) code_epoch: ExecutionClock,
    pub(crate) control: W,
}

/// An owner may expose its existing page store to word accesses. Only
/// the page walk is type-erased. Both handles borrow the same allocation.
#[derive(Clone)]
pub struct WordPages(pub(crate) Rc<RefCell<Paged<dyn PageWalk>>>);

// The generated lookup sees only committed translations and the current
// backing/watch state. The Rc, page directory and individual pages cannot
// move during a synchronous call. The page owner alone retains grants
// and revokes them at the same points that change the underlying rights.
#[repr(C)]
pub(crate) struct WordView {
    cache: u32,
    pages: u32,
    clock: u32,
    grants: u32,
    expected: u64,
}

impl Default for WordView {
    fn default() -> Self {
        // A disabled view still permits an unconditional probe. Empty
        // biases miss, and cache == 0 rejects every attempted refill.
        static EMPTY: Grants = Grants::EMPTY;
        Self { cache: 0, pages: 0, clock: 0, grants: core::ptr::addr_of!(EMPTY) as u32, expected: 0 }
    }
}

/// The same grants over the memory of one process. Its owner is the page
/// map: there is no privilege, no second root and no translation cache to
/// refill from, so only a completed access through the owner fills one.
#[derive(Default)]
pub(crate) struct ProcessGrants {
    grants: Option<Box<Grants>>,
    watched: u64,
}

impl ProcessGrants {
    /// Grants to store end when any placement starts to watch a frame.
    pub(super) fn view(&mut self, watched: u64) -> WordView {
        let Some(grants) = &mut self.grants else { return WordView::default() };
        if self.watched != watched {
            grants.revoke_writes();
            self.watched = watched;
        }
        WordView { grants: core::ptr::from_mut(&mut **grants) as usize as u32, ..WordView::default() }
    }

    pub(super) fn revoke(&mut self) {
        if let Some(grants) = &mut self.grants { grants.revoke(); }
    }

    pub(super) fn loads(&self, page: u64) -> bool {
        self.grants.as_ref().is_some_and(|g| g.read[page as usize % STREAMS].base == page << 12)
    }

    pub(super) fn stores(&self, page: u64) -> bool {
        self.grants.as_ref().is_some_and(|g| g.write[page as usize % STREAMS].base == page << 12)
    }

    pub(super) fn fill(&mut self, page: u64, data: usize, access: u8) {
        let grants = self.grants.get_or_insert_with(|| Box::new(Grants::EMPTY));
        let (i, base) = (page as usize % STREAMS, page << 12);
        let (bank, class) = if access == WRITE { (&mut grants.write, 1) } else { (&mut grants.read, 0) };
        bank[i] = Grant { base, bias: (data as u32).wrapping_sub(base as u32), pfn: u32::MAX };
        grants.filled[(base >> 63) as usize][class] |= 1 << (i / LINE);
    }
}

impl WordPages {
    pub(super) fn view(&self, expected: u64) -> WordView {
        let mut space = self.0.borrow_mut();
        if space.code_epoch.get() != expected { return WordView::default(); }
        let (root, user) = (space.pages.grants.active, (space.epoch & 1) as usize);
        WordView {
            grants: core::ptr::addr_of_mut!(space.pages.grants.tables[root][user]) as u32,
            cache: self.0.as_ptr() as *const () as u32,
            pages: space.pages.state.as_ptr() as u32,
            clock: space.code_epoch.0.as_ptr() as u32,
            expected,
        }
    }
}

// The emitter also runs in native tests. Model the page table pointer
// with the Wasm32 field width there, even on a 64-bit host.
pub(crate) mod word_offset {
    use super::{Grant, Page, Paged, Translation, WordView};
    use core::mem::{offset_of, size_of};

    pub const CACHE: u32 = offset_of!(WordView, cache) as u32;
    pub const PAGES: u32 = offset_of!(WordView, pages) as u32;
    pub const CLOCK: u32 = offset_of!(WordView, clock) as u32;
    pub const GRANTS: u32 = offset_of!(WordView, grants) as u32;
    pub const EXPECTED: u32 = offset_of!(WordView, expected) as u32;
    pub const PFN: u32 = offset_of!(Grant, pfn) as u32;

    pub const SMALL: u32 = offset_of!(Paged<()>, translations) as u32;
    pub const LARGE: u32 = offset_of!(Paged<()>, large) as u32;
    pub const UPPER_SINCE: u32 = offset_of!(Paged<()>, upper_since) as u32;
    pub const ENTRY_BYTES: usize = size_of::<Translation>();
    pub const TAG: u32 = offset_of!(Translation, tag) as u32;
    pub const BASE: u32 = offset_of!(Translation, base) as u32;

    type Descriptor = Page<u32>;
    pub const PAGE_BYTES: usize = size_of::<Descriptor>();
    pub const TABLE: u32 = offset_of!(Descriptor, table) as u32;
    pub const CODE: u32 = offset_of!(Descriptor, code) as u32;
    pub const WATCHED: u32 = offset_of!(Descriptor, watched) as u32;
    pub const ALIASES: u32 = offset_of!(Descriptor, aliases) as u32;
    const _: () = assert!(PAGE_BYTES.is_power_of_two());
}

// Keep independent checks on the actual Wasm32 ABI. The combined
// code/hold guard relies on those two bytes being adjacent.
#[cfg(target_arch = "wasm32")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(WordView, cache) == 0 && offset_of!(WordView, pages) == 4);
    assert!(offset_of!(WordView, clock) == 8 && offset_of!(WordView, expected) == 16);
    assert!(offset_of!(WordView, grants) == 12);
    assert!(FILLED as usize == 2 * STREAMS * STRIDE as usize);
    assert!(STRIDE == 16 && STREAMS.is_power_of_two() && STREAMS > 1);
    assert!(PAGE == 4096 && SLOTS.is_power_of_two());
    assert!(offset_of!(Paged<()>, epoch) == 0 && offset_of!(Paged<()>, translations) == 8);
    assert!(size_of::<Translation>() == 24 && offset_of!(Translation, epoch) == 0);
    assert!(offset_of!(Translation, tag) == 8 && offset_of!(Translation, base) == 16);
    assert!(LARGE_SLOTS.is_power_of_two() && LARGE_SLOTS <= 1 << (32 - LARGE_PAGE.ilog2()));
    assert!(offset_of!(Paged<()>, large) == 8 + 2 * SLOTS * 24);
    assert!(offset_of!(Paged<()>, upper_since) == 8 + (2 * SLOTS + LARGE_SLOTS) * 24);
    assert!(offset_of!(Page, code) == word_offset::CODE as usize);
    assert!(offset_of!(Page, hold) == word_offset::CODE as usize + 1);
    assert!(offset_of!(Page, watched) == word_offset::WATCHED as usize);
    assert!(offset_of!(Page, aliases) == word_offset::ALIASES as usize);
    assert!(offset_of!(Page, table) == word_offset::TABLE as usize);
    assert!(size_of::<Page>() == word_offset::PAGE_BYTES);
    assert!(offset_of!(Page, hold) == 9 && offset_of!(Page, aliases) == 24);
    assert!(size_of::<Page>() == 32 && offset_of!(Page, data) == 0);
    assert!(offset_of!(Page, table) == 4 && offset_of!(Page, code) == 8);
    assert!(offset_of!(Page, watched) == 10);
};

impl<W: PageWalk> Paged<W> {
    pub(crate) fn new(bytes: usize, control: W) -> Self {
        Self {
            pages: Pages::new(bytes / PAGE),
            translations: [Translation::default(); SLOTS],
            displaced: [Translation::default(); SLOTS],
            large: [Translation::default(); LARGE_SLOTS],
            epoch: 2,
            upper_since: 2,
            code_epoch: ExecutionClock::new(),
            control,
        }
    }
}

impl<W: PageWalk + ?Sized> Paged<W> {
    pub(crate) fn flush_translations(&mut self) {
        self.pages.grants.revoke();
        self.epoch += 2;
        self.upper_since = self.epoch & !1;
    }

    /// Retire lower-half translations only: the walks of upper-half
    /// entries are unchanged, and their next lookup renews them.
    pub(crate) fn flush_lower(&mut self) {
        self.pages.grants.revoke_lower();
        self.epoch += 2;
    }

    /// Another root with the same upper half. Its own lower-half grants
    /// survive if it was the previous one.
    pub(crate) fn switch_lower(&mut self, returning: bool) {
        self.pages.grants.switch_root(returning);
        self.epoch += 2;
    }

    #[inline]
    fn live(&self, t: &Translation) -> bool {
        t.epoch == self.epoch
            || t.tag >> 63 != 0 && t.epoch & !1 >= self.upper_since && (t.epoch ^ self.epoch) & 1 == 0
    }

    pub fn invalidate(&mut self) {
        self.flush_translations();
        self.code_epoch.advance();
    }

    pub(crate) fn select_privilege(&mut self, user: bool) {
        self.epoch = (self.epoch & !1) | u64::from(user);
        self.code_epoch.set_user(user);
    }

    // Writes to a watched page table already revoke every dependent
    // slice. INVLPG also drops the covering receipt in each access bank.
    pub(crate) fn invalidate_page(&mut self, va: u64) {
        self.pages.grants.revoke_page(va);
        for access in [READ, WRITE, EXECUTE] {
            let (wide, key) = Translation::large(va, access);
            if self.large[wide].tag == key { self.large[wide] = Translation::default(); }
            let (slot, tag) = Translation::key(va, access);
            for t in [&mut self.translations[slot], &mut self.displaced[Translation::alternate(tag)]] {
                if t.tag == tag { *t = Translation::default(); }
            }
        }
    }

    pub fn byte(&self, at: u64) -> Option<u8> {
        let i = usize::try_from(at / PAGE as u64).ok()?;
        self.pages.state.get(i)?;
        Some(self.pages.data(i)[at as usize % PAGE])
    }

    pub fn put(&mut self, mut at: usize, mut data: &[u8]) {
        while !data.is_empty() {
            let n = data.len().min(PAGE - at % PAGE);
            self.put_page(at, &data[..n]);
            at += n;
            data = &data[n..];
        }
    }

    /// One nonempty physical fragment. All stores consume the same watches,
    /// including scalar operands and the two halves of a split store.
    #[inline]
    fn put_page(&mut self, at: usize, data: &[u8]) {
        self.store(at, data.len(), |dst| dst.copy_from_slice(data));
    }

    #[inline]
    fn store(&mut self, at: usize, n: usize, put: impl FnOnce(&mut [u8])) {
        let offset = at % PAGE;
        let page = &self.pages.state[at / PAGE];
        if !page.code && page.watched == 0 {
            put(&mut self.pages.writable(at / PAGE)[offset..offset + n]);
            return;
        }
        // Rewriting a walked entry with its own value changes no
        // translation: page-table copies of a shared half keep watches.
        let mut old = [0u8; 16];
        let same = n <= old.len() && !page.overlaps(offset, n);
        if same { old[..n].copy_from_slice(&self.pages.data(at / PAGE)[offset..offset + n]); }
        let bytes = self.pages.writable(at / PAGE);
        put(&mut bytes[offset..offset + n]);
        if same && bytes[offset..offset + n] == old[..n] { return; }
        self.changed(at, n);
    }

    #[inline(never)]
    pub(crate) fn changed(&mut self, at: usize, n: usize) {
        let active = self.control.root() == Some(at / PAGE);
        let page = &mut self.pages.state[at / PAGE];
        let offset = at % PAGE;
        // A write consumes only the watches it overlaps. Reusing a
        // former table as a data buffer cannot invalidate every store.
        // The upper half of a top-level table other than the active root
        // is reached only through a later CR3 load, which compares it.
        let (taken, touched) = page.consume(offset, n, active);
        let changed_code = page.overlaps(offset, n);
        if taken & super::ROOT != 0 && offset + n > PAGE / 2 { self.pages.alike.clear(); }
        // An entry walked only for lower-half addresses cannot change an
        // upper-half translation; kernel proofs survive user unmapping.
        let upper = touched & super::UPPER != 0;
        if touched != 0 && !upper { self.flush_lower(); }
        else if touched != 0 { self.flush_translations(); }
        else if changed_code { self.pages.grants.revoke(); }
        if changed_code || upper && touched & EXECUTE != 0 {
            self.code_epoch.advance();
        } else if touched & EXECUTE != 0 {
            self.code_epoch.advance_lower();
        }
        if changed_code { self.pages.state[at / PAGE].invalidate_code(); }
    }

    // No walk, watch consumption or code invalidation inside a granted loop.
    pub(crate) fn plain_page(&self, va: u64, access: u8) -> Option<usize> {
        let i = self.cached_page(va, access)?;
        let p = &self.pages.state[i];
        (p.watches().is_none() && (access != super::WRITE || !p.code)).then_some(i)
    }

    // Only committed entries have already installed accessed/dirty bits.
    // A miss here never walks or publishes a speculative translation.
    pub(crate) fn cached_page(&self, va: u64, access: u8) -> Option<usize> {
        let (slot, tag) = Translation::key(va, access);
        [self.translations[slot], self.displaced[Translation::alternate(tag)]]
            .into_iter().find(|t| t.tag == tag && self.live(t)).map(|t| t.base / PAGE)
    }

    #[inline]
    pub(crate) fn translate(&mut self, va: u64, access: u8, commit: bool) -> Result<usize, Fault> {
        let (slot, tag) = Translation::key(va, access);
        let t = self.translations[slot];
        if t.epoch == self.epoch && t.tag == tag {
            return Ok(t.base | (va as usize & (PAGE - 1)));
        }
        self.refill(va, access, commit, tag, slot, t)
    }

    #[inline(never)]
    fn refill(
        &mut self, va: u64, access: u8, commit: bool, tag: u64, slot: usize, old: Translation,
    ) -> Result<usize, Fault> {
        let other = self.displaced[Translation::alternate(tag)];
        let at = if old.tag == tag && self.live(&old) {
            // A surviving upper-half entry: renew it in place.
            self.translations[slot].epoch = self.epoch;
            return Ok(old.base | (va as usize & (PAGE - 1)));
        } else if other.tag == tag && self.live(&other) {
            other.base | (va as usize & (PAGE - 1))
        } else {
            // Probing a permission never satisfies the first real access.
            // Publish only after the walk has installed accessed/dirty bits.
            let (wide, key) = Translation::large(va, access);
            let t = self.large[wide];
            if t.tag == key && self.live(&t) {
                self.large[wide].epoch = self.epoch;
                let at = t.base | (va as usize & (LARGE_PAGE - 1));
                if !commit { return Ok(at); }
                at
            } else {
                let (at, large) = self.control.resolve(&mut self.pages, &self.code_epoch, va, access, commit)?;
                if !commit { return Ok(at); }
                if large {
                    self.large[wide] = Translation {
                        epoch: self.epoch, tag: key, base: at & !(LARGE_PAGE - 1),
                    };
                }
                at
            }
        };
        if self.live(&old) {
            self.displaced[Translation::alternate(old.tag)] = Translation { epoch: self.epoch, ..old };
        }
        self.translations[slot] = Translation { epoch: self.epoch, tag, base: at & !(PAGE - 1) };
        Ok(at)
    }

    pub(crate) fn check(&mut self, mut va: u64, mut n: usize, access: u8) -> Result<(), Fault> {
        while n != 0 {
            self.translate(va, access, false)?;
            let next = n.min(PAGE - va as usize % PAGE);
            n -= next;
            if n != 0 {
                va = va.checked_add(next as u64).ok_or(Fault {
                    address: va,
                    access,
                    present: false,
                })?;
            }
        }
        Ok(())
    }

    #[inline]
    pub(super) fn read_word(&mut self, address: u64, length: usize) -> Result<u64, Fault> {
        let offset = address as usize % PAGE;
        if length > PAGE - offset {
            let mut bytes = [0; 8];
            self.read(address, &mut bytes[..length])?;
            return Ok(u64::from_le_bytes(bytes));
        }
        if length == 0 {
            return Ok(0);
        }
        let at = self.translate(address, READ, true)?;
        Ok(load_word(&self.pages.data(at / PAGE)[offset..offset + length]))
    }
    #[inline(never)]
    pub(crate) fn read(&mut self, address: u64, bytes: &mut [u8]) -> Result<(), Fault> {
        let mut start = 0;
        while start < bytes.len() {
            let va = address.checked_add(start as u64).ok_or(Fault {
                address,
                access: READ,
                present: false,
            })?;
            let at = self.translate(va, READ, true)?;
            let pos = at % PAGE;
            let len = (PAGE - pos).min(bytes.len() - start);
            let out = &mut bytes[start..start + len];
            out.copy_from_slice(&self.pages.data(at / PAGE)[pos..pos + len]);
            start += len;
        }
        Ok(())
    }
    #[inline]
    pub(super) fn write_word(&mut self, address: u64, length: usize, value: u64) -> Result<(), Fault> {
        if length > PAGE - address as usize % PAGE {
            return self.write(address, &value.to_le_bytes()[..length]);
        }
        if length != 0 {
            let at = self.translate(address, WRITE, true)?;
            self.store(at, length, |dst| store_word(dst, value));
        }
        Ok(())
    }
    #[inline(never)]
    pub(crate) fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
        // Resolve both ends before changing any guest byte, including
        // when the first store would itself change the next translation.
        if bytes.len() <= PAGE - address as usize % PAGE {
            if !bytes.is_empty() {
                let at = self.translate(address, WRITE, true)?;
                self.put_page(at, bytes);
            }
            return Ok(());
        }
        self.check(address, bytes.len(), WRITE)?;
        let mut ranges = Vec::new();
        let mut start = 0;
        while start < bytes.len() {
            let at = self.translate(address + start as u64, WRITE, true)?;
            let n = (PAGE - at % PAGE).min(bytes.len() - start);
            ranges.push((at, &bytes[start..start + n]));
            start += n;
        }
        for (at, data) in ranges {
            self.put_page(at, data);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../test/unit/mem/pages.rs"]
mod tests;
