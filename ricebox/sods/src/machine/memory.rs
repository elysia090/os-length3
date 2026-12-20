//! Physical storage implements the same byte and execution-grant contract
//! as the task-owned address space. Unwritten RAM reads as zero.
use crate::{
    cache::ByteSource,
    inline::InlineBuf,
    memory::{
        EXECUTE, ExecutionClock, ExternalMemory, Fault, PAGE, Progress, READ, Transfer, WRITE, WordPages,
        pages::{Page, PageWalk, Paged},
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

pub(super) struct Control {
    probes: [ExecuteProbe; PROBES],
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
                probes: [ExecuteProbe::default(); PROBES],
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
            self.invalidate();
        }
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
    fn resolve(
        &self,
        pages: &mut [Page],
        clock: &ExecutionClock,
        va: u64,
        access: u8,
        commit: bool,
    ) -> Result<usize, Fault> {
        self.walk(pages, clock, va, access, commit, None)
    }
}

impl Control {
    fn walk(
        &self,
        pages: &mut [Page],
        clock: &ExecutionClock,
        va: u64,
        access: u8,
        commit: bool,
        mut tables: Option<&mut Tables>,
    ) -> Result<usize, Fault> {
        let fault = |present| Fault {
            address: va,
            access,
            present,
        };
        let physical = |pa: u64| {
            usize::try_from(pa)
                .ok()
                .filter(|&p| p / PAGE < pages.len())
                .ok_or_else(|| fault(false))
        };
        if self.cr[0] >> 31 & 1 == 0 {
            return physical(va);
        }
        // Four-level IA-32e. Do not approximate unsupported paging modes.
        if self.efer & (1 << 10) == 0 || self.cr[4] & (1 << 12) != 0 || !matches!(va >> 47, 0 | 0x1ffff) {
            return Err(fault(true));
        }
        let mut base = self.cr[3] & ADDRESS;
        for shift in [39, 30, 21, 12] {
            let at = base + ((va >> shift) & 511) * 8;
            let pos = usize::try_from(at).map_err(|_| fault(false))?;
            let page = pages.get_mut(pos / PAGE).ok_or_else(|| fault(false))?;
            if let Some(log) = tables.as_mut() {
                // An A/D update on a code page can change a later instruction.
                if page.code {
                    return Err(fault(true));
                }
                log.push(pos / PAGE);
            }
            let bytes = page.data.as_mut().ok_or_else(|| fault(false))?;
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
                let table = page.table.get_or_insert_with(|| Box::new([0; PAGE / 8]));
                table[offset / 8] |= access;
            }
            if commit {
                let mask = if leaf && access & WRITE != 0 { 0x60 } else { 0x20 };
                if bytes[offset] & mask != mask {
                    bytes[offset] |= mask;
                    if page.code {
                        page.code = false;
                        clock.advance();
                        page.version = page.version.wrapping_add(1);
                    }
                }
            }
            if leaf {
                let low = (1 << shift) - 1;
                let pa = (base & !low) | (va & low);
                return usize::try_from(pa)
                    .ok()
                    .filter(|&p| p / PAGE < pages.len())
                    .ok_or_else(|| fault(false));
            }
        }
        unreachable!()
    }
}

impl ExternalMemory for Ram {
    fn transfer(&self, mut request: Transfer) -> Option<Progress> {
        if request.count < 2 {
            return None;
        }
        let mut space = self.0.borrow_mut();
        let s = &mut *space;
        // Resolve both operands without setting A/D bits, including the
        // case where one aliases a page table used by the other.
        let mut tables = Tables::default();
        let mut resolve = |va, access| {
            s.control
                .walk(&mut s.pages, &s.code_epoch, va, access, false, Some(&mut tables))
                .map(|p| p / PAGE)
        };
        let src = request.source.map(|a| resolve(a, READ)).transpose().ok()?;
        let access = if request.read_only() { READ } else { WRITE };
        let dst = request.destination.map(|a| resolve(a, access)).transpose().ok()?;
        // Neither endpoint may alias a walk used by this transfer.
        // Previous use as a page table alone imposes no restriction.
        if src.into_iter().chain(dst).any(|i| tables.contains(&i)) {
            return None;
        }
        if access == WRITE {
            let page = &s.pages[dst?];
            if page.code {
                return None;
            }
            if let Some(masks) = &page.table {
                // Only an executable translation can change the next
                // instruction inside the grant. Stop before that whole
                // element, including an unaligned or descending write.
                let span = request.span(request.destination?);
                let start = span.start / 8;
                let entries = &masks[start..=(span.end - 1) / 8];
                let watched = |m: &u8| m & EXECUTE != 0;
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
                    if request.count < 2 {
                        return None;
                    }
                }
            }
        }
        // No callout or retranslation boundary while the owner is borrowed.
        // Accessed and dirty bits are idempotent on these ordinary pages.
        if let Some(a) = request.source {
            s.translate(a, READ, true).unwrap();
        }
        if let Some(a) = request.destination {
            s.translate(a, access, true).unwrap();
        }
        fn data(p: &Page) -> &[u8] {
            p.data.as_deref().unwrap_or(&[0; PAGE])
        }
        if request.read_only() {
            return Some(request.read(data(&s.pages[src.unwrap()]), dst.map(|i| data(&s.pages[i]))));
        }
        let to = dst.unwrap();
        let (before, rest) = s.pages.split_at_mut(to);
        let (page, after) = rest.split_first_mut().unwrap();
        let other = src
            .filter(|&i| i != to)
            .map(|i| data(if i < to { &before[i] } else { &after[i - to - 1] }));
        let bytes = page.data.get_or_insert_with(|| Box::new([0; PAGE]));
        let done = request.write(&mut bytes[..], other);
        if page.table.is_some() {
            // Apply the ordinary store notification once to the exact
            // committed interval, expiring all affected data translations.
            let span = request.span(request.destination.unwrap());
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
        let p = &mut s.pages[frame as usize];
        p.code = true;
        let offset = at % PAGE;
        let n = dst.len().min(PAGE - offset);
        match &p.data {
            Some(data) => dst[..n].copy_from_slice(&data[offset..offset + n]),
            None => dst[..n].fill(0),
        }
        Ok((
            ByteSource {
                frame,
                offset: offset as u16,
                mapping: p.version,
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
        usize::from(start.offset) + usize::from(len) <= PAGE && self.refetch(address, start)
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
            && s.pages[at / PAGE].version == source.mapping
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
