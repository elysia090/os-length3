//! Physical storage implements the same byte and execution-grant contract
//! as the task-owned address space. Unwritten RAM reads as zero.
use crate::{
    mem::index::ByteSource,
    support::inline_storage::InlineBuf,
    mem::{
        EXECUTE, ExecutionClock, ExternalMemory, Fault, PAGE, Progress, READ, Transfer, WRITE, WordPages,
        pages::{Pages, PageWalk, Paged, LARGE_PAGE},
    },
};
use std::{cell::RefCell, rc::Rc};

type Tables = InlineBuf<usize, 8>;
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;

#[derive(Clone)]
pub(super) struct Ram(pub Rc<RefCell<Space>>);
pub(super) type Space = Paged<Control>;

// Only successful instruction probes install watches for every level.
// These answers can never satisfy a committed fetch, load or store.
#[derive(Clone, Copy, Default)]
struct ExecuteProbe {
    epoch: u64,
    page: u64,
    frame: usize,
}

const PROBES: usize = 64;

#[derive(Clone)]
pub(super) struct Control {
    pub(super) batch: Option<(usize, usize)>,
    probes: [ExecuteProbe; PROBES],
    other_root: Option<u64>,
    pub cr: [u64; 9],
    pub efer: u64,
    pub user: bool,
}

impl Ram {
    pub fn new(bytes: usize) -> Self {
        let mut cr = [0; 9];
        cr[0] = 0x11;
        Self(Rc::new(RefCell::new(Paged::new(
            bytes,
            Control {
                batch: None,
                probes: [ExecuteProbe::default(); PROBES],
                other_root: None,
                cr,
                efer: 0,
                user: false,
            },
        ))))
    }
}

// Machine instructions access control registers through the same
// exclusive borrow that protects translations and physical bytes.
impl std::ops::Deref for Space {
    type Target = Control;
    fn deref(&self) -> &Control {
        &self.control
    }
}
impl std::ops::DerefMut for Space {
    fn deref_mut(&mut self) -> &mut Control {
        &mut self.control
    }
}

impl Space {
    pub fn set_user(&mut self, user: bool) {
        if self.user != user {
            self.user = user;
            self.select_privilege(user);
        }
    }
    // Every committed translation and proof is valid for the active root:
    // each entry of its walk is watched, so the cache is coherent and a
    // reload of the same root keeps it. A new root whose upper half equals
    // the outgoing one keeps every upper-half translation and proof. Only
    // a return to the other recent root can reuse a lower-half proof.
    pub(super) fn reload_root(&mut self, value: u64) {
        let old = std::mem::replace(&mut self.cr[3], value) & ADDRESS;
        let root = value & ADDRESS;
        if old == root { return; }
        if self.upper_half(old) != self.upper_half(root) {
            self.flush_translations();
            self.code_epoch.advance();
        } else {
            self.watch_upper_half(root);
            self.flush_lower();
            if self.other_root.is_some_and(|saved| saved != root) {
                self.code_epoch.advance_lower();
            }
        }
        self.other_root = Some(old);
        self.code_epoch.switch_root();
    }

    fn upper_half(&self, root: u64) -> &[u8] {
        &self.pages.data(root as usize / PAGE)[PAGE / 2..]
    }

    /// The kept upper half was proved through another root. Watch the
    /// incoming copy, so a write there retires it too.
    fn watch_upper_half(&mut self, root: u64) {
        use crate::mem::{EXECUTE, ROOT, UPPER};
        let page = &mut self.pages.state[root as usize / PAGE];
        for offset in (PAGE / 2..PAGE).step_by(8) {
            page.watch(offset, EXECUTE | UPPER | ROOT);
        }
    }

    /// Return to a checkpoint: restore its memory and control state. A
    /// kernel translation proof survives if the walk behind it reads the
    /// same entries as before (`Execution.walk_moved`).
    pub(super) fn roll_back(&mut self, saved: &Control) -> usize {
        let old = self.upper_half(self.cr[3] & ADDRESS).to_vec();
        let same_mode = (self.cr[0], self.cr[4], self.efer) == (saved.cr[0], saved.cr[4], saved.efer);
        let (count, kept) = self.pages.rollback();
        self.control.clone_from(saved);
        self.flush_translations();
        let root = self.cr[3] & ADDRESS;
        if kept && same_mode && old == self.upper_half(root) {
            self.watch_upper_half(root);
            self.code_epoch.advance_lower();
        } else {
            self.code_epoch.advance();
        }
        self.select_privilege(saved.user);
        count
    }

    pub(super) fn invalidate_address(&mut self, address: u64) {
        self.invalidate_page(address);
        let page = address / PAGE as u64;
        let probe = &mut self.probes[page as usize % PROBES];
        if probe.page == page { *probe = ExecuteProbe::default(); }
    }

    fn probe_execute(&mut self, address: u64) -> Result<usize, Fault> {
        let epoch = self.code_epoch.get();
        let page = address / PAGE as u64;
        let slot = page as usize % PROBES;
        let probe = self.probes[slot];
        if probe.epoch == epoch && probe.page == page {
            return Ok(probe.frame * PAGE + address as usize % PAGE);
        }
        let at = self.translate(address, EXECUTE, false)?;
        self.probes[slot] = ExecuteProbe { epoch, page, frame: at / PAGE };
        Ok(at)
    }

    pub fn inspect(&mut self, address: u64) -> Option<u8> {
        let at = self.probe_execute(address).ok()?;
        self.byte(at as u64)
    }
}

impl PageWalk for Control {
    fn root(&self) -> Option<usize> {
        usize::try_from((self.cr[3] & ADDRESS) / PAGE as u64).ok()
    }
    fn resolve(
        &self,
        pages: &mut Pages,
        clock: &ExecutionClock,
        va: u64,
        access: u8,
        commit: bool,
    ) -> Result<(usize, bool), Fault> {
        self.walk(pages, clock, va, access, commit, None)
    }
}

impl Control {
    // Keep the sparse GPA holes out of the page directory. Only normal RAM
    // may supply a page table. No writable GPA aliases the read-only slot.
    pub(super) fn backing(&self, pa: u64, access: u8) -> Option<usize> {
        let p = usize::try_from(pa).ok()?;
        if let Some((ram, len)) = self.batch {
            if p < ram { return Some(p); }
            if (super::ROOT..super::ROOT + len).contains(&p) && access & WRITE == 0 {
                return Some(ram + p - super::ROOT);
            }
            if (super::IO..super::IO + 4 * PAGE).contains(&p) {
                return Some(ram + len + (p - super::IO));
            }
            return None;
        }
        Some(p)
    }

    fn walk(
        &self,
        pages: &mut Pages,
        clock: &ExecutionClock,
        va: u64,
        access: u8,
        commit: bool,
        mut tables: Option<&mut Tables>,
    ) -> Result<(usize, bool), Fault> {
        let fault = |present| Fault {
            address: va,
            access,
            present,
        };
        let frames = pages.state.len();
        let physical = |pa: u64| {
            self.backing(pa, access)
                .filter(|&p| p / PAGE < frames)
                .ok_or_else(|| fault(false))
        };
        if self.cr[0] >> 31 & 1 == 0 {
            return physical(va).map(|at| (at, false));
        }
        // Four-level IA-32e. Do not approximate unsupported paging modes.
        if self.efer & (1 << 10) == 0 || self.cr[4] & (1 << 12) != 0 || !matches!(va >> 47, 0 | 0x1ffff) {
            return Err(fault(true));
        }
        let mut base = self.cr[3] & ADDRESS;
        for shift in [39, 30, 21, 12] {
            let at = base + ((va >> shift) & 511) * 8;
            let pos = usize::try_from(at).map_err(|_| fault(false))?;
            if self.batch.is_some_and(|(ram, _)| pos >= ram) { return Err(fault(false)); }
            let (page, bytes) = pages.table(pos / PAGE).ok_or_else(|| fault(false))?;
            if let Some(log) = tables.as_mut() {
                // An A/D update on a code page can change a later instruction.
                if page.code {
                    return Err(fault(true));
                }
                log.push(pos / PAGE);
            }
            let offset = pos % PAGE;
            let entry = u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
            if entry & 1 == 0 {
                return Err(fault(false));
            }
            if (self.user && entry & 4 == 0)
                || (access & WRITE != 0 && (self.user || self.cr[0] & 0x10000 != 0) && entry & 2 == 0)
                || (entry >> 63 != 0 && (self.efer & 0x800 == 0 || access & EXECUTE != 0))
            {
                return Err(fault(true));
            }
            base = entry & ADDRESS;
            let leaf = shift == 12 || entry & 128 != 0;
            if leaf && (shift == 39 || (base & ((1 << shift) - 1) & !0x1000) != 0) {
                return Err(fault(true));
            }
            // A permission-only execution check can renew an existing
            // plan. Watch its entire walk, without setting guest A/D bits
            // or creating a committed translation.
            if commit || access & EXECUTE != 0 {
                let top = if shift == 39 { crate::mem::ROOT } else { crate::mem::NESTED };
                page.watch(offset, access | top | if va >> 47 != 0 { crate::mem::UPPER } else { 0 });
            }
            if commit {
                let mask = if leaf && access & WRITE != 0 { 0x60 } else { 0x20 };
                if bytes[offset] & mask != mask {
                    pages.accessed(pos / PAGE, offset, mask, clock);
                }
            }
            if leaf {
                let low = (1 << shift) - 1;
                let pa = (base & !low) | (va & low);
                let at = physical(pa)?;
                // Only private RAM has an identity mapping throughout
                // every full extent. A sparse GPA hole, the image and I/O
                // always retain their individual backing checks.
                let ram = self.batch.map_or(pages.state.len() * PAGE, |(ram, _)| ram);
                let whole = shift >= LARGE_PAGE.ilog2() && (pa | (LARGE_PAGE - 1) as u64) < ram as u64;
                return Ok((at, whole));
            }
        }
        unreachable!()
    }
}

impl ExternalMemory for Ram {
    fn transfer(&self, mut request: Transfer) -> Option<Progress> {
        if request.count == 0 {
            return None;
        }
        let mut space = self.0.borrow_mut();
        let s = &mut *space;
        // With committed translations of both endpoints nothing walks, so
        // only a written entry can change a translation this transfer uses.
        // A live translation keeps a watch on every entry of its walk, and
        // the walk of an address reads one fixed index per level. A page
        // watched at none of those indices for either endpoint cannot hold
        // one of them; its other watches are still consumed by changed().
        // Otherwise probe both before touching A/D bits.
        let access = if request.read_only() { READ } else { WRITE };
        let endpoints = [request.source, request.destination];
        let cached = |a: Option<u64>, kind| -> Option<Option<usize>> {
            let Some(a) = a else { return Some(None) };
            let i = s.cached_page(a, kind)?;
            let page = &s.pages.state[i];
            let active = s.control.root() == Some(i);
            let clear = match page.watches() {
                None => true,
                Some(masks) => kind == READ || endpoints.iter().flatten().all(|&x| {
                    [39, 30, 21, 12].iter()
                        .all(|shift| crate::mem::live_mark(masks[(x >> shift) as usize & 511], active) == 0)
                }),
            };
            (clear && (kind != WRITE || !page.code)).then_some(Some(i))
        };
        let ready = cached(request.source, READ).zip(cached(request.destination, access));
        let (src, dst) = if let Some(pair) = ready { pair } else {
            let mut tables = Tables::default();
            let mut resolve = |va, access| {
                s.control
                    .walk(&mut s.pages, &s.code_epoch, va, access, false, Some(&mut tables))
                    .map(|(p, _)| p / PAGE)
            };
            let src = request.source.map(|a| resolve(a, READ)).transpose().ok()?;
            let dst = request.destination.map(|a| resolve(a, access)).transpose().ok()?;
            // Neither endpoint may alias a walk used by this transfer.
            // Previous use as a page table alone imposes no restriction.
            if src.into_iter().chain(dst).any(|i| tables.contains(&i)) {
                return None;
            }
            (src, dst)
        };
        if access == WRITE {
            let active = s.control.root() == dst;
            let page = &s.pages.state[dst?];
            if page.code {
                return None;
            }
            if let Some(masks) = page.watches() {
                // Only an executable translation can change the next
                // instruction inside the grant. Stop before that whole
                // element, including an unaligned or descending write.
                let span = request.span(request.destination?);
                let start = span.start / 8;
                let entries = &masks[start..=(span.end - 1) / 8];
                let watched = |m: &u8| crate::mem::live_mark(*m, active) & EXECUTE != 0;
                let room = if request.backward {
                    entries
                        .iter()
                        .rposition(watched)
                        .map(|i| span.end.saturating_sub(8 * (start + i + 1)))
                } else {
                    entries
                        .iter()
                        .position(watched)
                        .map(|i| (8 * (start + i)).saturating_sub(span.start))
                };
                if let Some(bytes) = room {
                    request.count = bytes / request.width;
                    if request.count == 0 {
                        return None;
                    }
                }
            }
        }
        // No callout or retranslation boundary while the owner is borrowed.
        // Accessed and dirty bits are idempotent on these ordinary pages.
        if ready.is_none() {
            if let Some(a) = request.source {
                s.translate(a, READ, true).unwrap();
            }
            if let Some(a) = request.destination {
                s.translate(a, access, true).unwrap();
            }
        }
        if request.read_only() {
            return Some(request.read(s.pages.data(src.unwrap()), dst.map(|i| s.pages.data(i))));
        }
        let to = dst.unwrap();
        let span = request.span(request.destination.unwrap());
        // A copy that rewrites walked entries with their own values, such
        // as a new root receiving the shared upper half, changes nothing.
        let watched = s.pages.state[to].watches().is_some();
        let old = (watched && !s.pages.state[to].overlaps(span.start, span.len()))
            .then(|| s.pages.data(to)[span.clone()].to_vec());
        let done = s.pages.transfer(request, to, src);
        if watched && old.as_deref() != Some(&s.pages.data(to)[span.clone()]) {
            // Apply the ordinary store notification once to the exact
            // committed interval, expiring all affected data translations.
            s.changed(to * PAGE + span.start, span.len());
        }
        Some(done)
    }

    fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault> {
        let mut byte = [0];
        let (source, _) = self.fetch_prefix(address, &mut byte)?;
        Ok((byte[0], source))
    }
    fn fetch_prefix(&self, address: u64, dst: &mut [u8]) -> Result<(ByteSource, usize), Fault> {
        let mut s = self.0.borrow_mut();
        let at = s.translate(address, EXECUTE, true)?;
        let frame = (at / PAGE) as u32;
        let offset = at % PAGE;
        let n = dst.len().min(PAGE - offset);
        let version = if s.batch.is_some_and(|(ram, len)| at >= ram && at < ram + len) {
            0 // immutable image, no store can reach this backing
        } else if n != 0 {
            s.pages.mark_code(frame as usize, offset, n)
        } else { s.pages.state[frame as usize].version };
        dst[..n].copy_from_slice(&s.pages.data(frame as usize)[offset..offset + n]);
        Ok((
            ByteSource {
                frame,
                offset: offset as u16,
                mapping: version,
            },
            n,
        ))
    }
    fn refetch(&self, address: u64, source: ByteSource) -> bool {
        self.fetch(address).is_ok_and(|(_, current)| current == source)
    }
    // A committed execute translation sets A and watches the PTEs and
    // the full physical frame. Changing any of them revokes code_epoch.
    fn uniform_fetch_page(&self) -> bool {
        true
    }
    fn refetch_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        // Fetch commits the accessed bits and code watch. A successful
        // translation preserves the page offset. Every later byte in this
        // same page has the same permission, frame and version.
        let off = usize::from(start.offset);
        if off + usize::from(len) > PAGE || !self.refetch(address, start) { return false; }
        let mut s = self.0.borrow_mut();
        if len > 1 && s.pages.state[start.frame as usize].code {
            s.pages.mark_code(start.frame as usize, off, len.into());
        }
        true
    }
    fn authorized_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        usize::from(start.offset) + usize::from(len) <= PAGE && self.authorized(address, start)
    }
    fn authorized(&self, address: u64, source: ByteSource) -> bool {
        let mut s = self.0.borrow_mut();
        let Ok(at) = s.probe_execute(address) else {
            return false;
        };
        at / PAGE == source.frame as usize
            && at % PAGE == source.offset as usize
            && s.pages.state[at / PAGE].version == source.mapping
    }
    fn epoch(&self) -> u64 {
        self.0.borrow().code_epoch.get()
    }
    fn execution_clock(&self) -> Option<ExecutionClock> {
        Some(self.0.borrow().code_epoch.clone())
    }
    fn permits(&self, address: u64, length: usize, access: u8) -> bool {
        self.check(address, length, access).is_ok()
    }
    fn check(&self, address: u64, length: usize, access: u8) -> Result<(), Fault> {
        self.0.borrow_mut().check(address, length, access)
    }
    fn word_pages(&self) -> Option<WordPages> {
        Some(WordPages(self.0.clone()))
    }
    fn read(&self, address: u64, bytes: &mut [u8]) -> Result<(), Fault> {
        self.0.borrow_mut().read(address, bytes)
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
        self.0.borrow_mut().write(address, bytes)
    }
}
