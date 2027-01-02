//! One bounded, ordered stream of reads and/or writes. A request has no
//! authority until its owner resolves the operands for this invocation.
use super::{EXECUTE, LogicalRange, Memory, PAGE, READ, WRITE};
use crate::mem::index::SpanIndex;
use std::ops::Range;
use std::rc::Rc;

fn page_elements(address: u64, width: usize, backward: bool) -> usize {
    let off = address as usize & (PAGE - 1);
    if off + width > PAGE {
        return 0;
    }
    if backward { off / width + 1 } else { (PAGE - off) / width }
}

pub(super) fn logical_elements(
    ranges: &[Rc<LogicalRange>],
    address: u64,
    width: usize,
    backward: bool,
    static_process: bool,
) -> usize {
    let page = page_elements(address, width, backward);
    if page == 0 {
        return 0;
    }
    // A bare page is sufficient for the resident page API, but cannot certify
    // a logical ELF/heap reservation for an active static-process profile.
    if ranges.is_empty() {
        return if static_process { 0 } else { page };
    }
    let Some(first_end) = address.checked_add(width as u64) else {
        return 0;
    };
    ranges
        .iter()
        .filter_map(|r| {
            let end = r.end.get();
            if r.start > address || first_end > end {
                return None;
            }
            let n = if backward {
                ((address - r.start) / width as u64).saturating_add(1)
            } else {
                (end - address) / width as u64
            };
            Some(n.min(page as u64) as usize)
        })
        .max()
        .unwrap_or(0)
}

/// `delta >= width`: every produced byte beyond the seed comes from an
/// already *finished* guest element, including when delta is not a multiple
/// of width. Grow the available source prefix, never read a future store.
fn expand(
    mut copy: impl FnMut(Range<usize>, usize),
    src: usize,
    dst: usize,
    width: usize,
    delta: usize,
    length: usize,
    backward: bool,
) {
    let mut done = 0;
    while done < length {
        let take = (delta + done).min(length - done);
        if backward {
            copy(src + width - take..src + width, dst + width - done - take);
        } else {
            copy(src..src + take, dst + done);
        }
        done += take;
    }
}

/// One element is read before it is written. A scan includes the first
/// element satisfying `(word == value) == equal`. No endpoint crosses a page.
#[derive(Clone, Copy)]
pub struct Transfer {
    pub(crate) source: Option<u64>,
    pub(crate) destination: Option<u64>,
    pub(crate) width: usize,
    pub(crate) backward: bool,
    pub(crate) count: usize,
    // Width is one whole lap. A word is one load/store within it.
    part: usize,
    alternating: bool,
    value: u64,
    // Each element of a fill is the one before plus this, under a mask.
    ramp: Option<(u64, u64)>,
    stop: Option<bool>,
    fold: Option<Fold>,
}

/// acc = acc * multiplier + element for each element read, where an
/// element is sign or zero filled from `part` bytes and then masked.
#[derive(Clone, Copy)]
pub struct Fold {
    pub multiplier: u64,
    pub initial: u64,
    pub signed: bool,
    pub mask: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub count: u32,
    pub last: u64,
    /// Remaining words of the final group in guest order, or the
    /// second comparison operand. Only requested words are defined.
    pub extra: [u64; 7],
    /// The accumulator before and after the last element of a fold.
    pub fold: [u64; 2],
}

impl Progress {
    pub(crate) fn word(&self, i: usize) -> u64 {
        if i == 0 { self.last } else { self.extra[i - 1] }
    }
}

impl Transfer {
    pub(crate) fn new(
        source: Option<u64>,
        destination: Option<u64>,
        width: usize,
        backward: bool,
        limit: u32,
    ) -> Self {
        Self::group(source, destination, width, 1, backward, limit, false)
    }

    pub(crate) fn group(
        source: Option<u64>,
        destination: Option<u64>,
        part: usize,
        words: usize,
        backward: bool,
        limit: u32,
        alternating: bool,
    ) -> Self {
        assert!((1..=8).contains(&part) && (1..=8).contains(&words));
        assert!(source.is_some() || destination.is_some());
        let width = part * words;
        let mut count = limit as usize;
        for address in source.into_iter().chain(destination) {
            count = count.min(page_elements(address, width, backward));
        }
        Self { source, destination, width, backward, count, part, alternating, value: 0, ramp: None, stop: None, fold: None }
    }
    pub(crate) fn fill(mut self, value: u64) -> Self {
        debug_assert!(self.source.is_none());
        self.value = value;
        self
    }
    /// The first element is the fill's value.
    pub(crate) fn ramp(mut self, step: u64, mask: u64) -> Self {
        debug_assert!(self.source.is_none() && self.width == self.part);
        self.ramp = Some((step, mask));
        self
    }
    /// The value of element `i` of a fill.
    fn element(self, i: usize) -> u64 {
        self.ramp.map_or(self.value, |(step, mask)| self.value.wrapping_add(step.wrapping_mul(i as u64)) & mask)
    }
    pub(crate) fn until(mut self, value: u64, equal: bool) -> Self {
        debug_assert!(self.source.is_some() && self.width == self.part);
        self.value = value;
        self.stop = Some(equal);
        self
    }

    pub(crate) fn fold(mut self, fold: Fold) -> Self {
        debug_assert!(self.destination.is_none() && self.stop.is_none() && self.width == self.part);
        self.fold = Some(fold);
        self
    }

    pub(crate) fn span(self, at: u64) -> Range<usize> {
        let offset = at as usize % PAGE;
        let bytes = self.count * self.width;
        let start = if self.backward { offset + self.width - bytes } else { offset };
        start..start + bytes
    }
    fn word(self, bytes: &[u8]) -> u64 {
        let mut word = [0; 8];
        word[..self.part].copy_from_slice(&bytes[..self.part]);
        u64::from_le_bytes(word)
    }

    pub(crate) fn read_only(self) -> bool {
        self.destination.is_none() || self.stop.is_some()
    }

    // Compare an ordered pair of reads or a read and one invariant.
    // The stopping pair is included. Never inspect the next element.
    pub(crate) fn read(self, page: &[u8], peer: Option<&[u8]>) -> Progress {
        let word = |bytes: &[u8], first: u64, i: usize| {
            let at = first as usize % PAGE;
            let offset = if self.backward { at - i * self.width } else { at + i * self.width };
            self.word(&bytes[offset..])
        };
        // A pair reading the very same bytes has a known comparison
        // throughout this authorized page. Only its endpoint is visible.
        let alias = peer.is_some_and(|p| std::ptr::eq(p, page))
            && self.source.unwrap() as usize % PAGE == self.destination.unwrap() as usize % PAGE;
        if let Some(f) = self.fold {
            return self.fold_page(&page[self.span(self.source.unwrap())], f);
        }
        if let Some(equal) = self.stop && !alias {
            let peer = peer.map(|p| &p[self.span(self.destination.unwrap())]);
            return self.scan_page(&page[self.span(self.source.unwrap())], peer, equal);
        }
        let mut i = match self.stop {
            None => self.count - 1,
            Some(false) if alias => self.count - 1,
            _ => 0,
        };
        loop {
            let a = word(page, self.source.unwrap(), i);
            let b = peer.map_or(self.value, |p| word(p, self.destination.unwrap(), i));
            i += 1;
            if i == self.count || self.stop == Some(a == b) {
                let mut done = Progress { count: i as u32, last: a, ..Progress::default() };
                done.extra[0] = b;
                return done;
            }
        }
    }

    /// The first element in guest order with `(a == b) == equal`, included.
    fn scan_page(self, bytes: &[u8], peer: Option<&[u8]>, equal: bool) -> Progress {
        fn run<const N: usize>(t: Transfer, bytes: &[u8], peer: Option<&[u8]>, equal: bool) -> usize {
            let value = t.value.to_le_bytes();
            let value: &[u8] = &value[..N];
            let hit = |a: &[u8], b: &[u8]| (a == b) == equal;
            match (peer, t.backward) {
                (Some(p), false) => bytes.chunks_exact(N).zip(p.chunks_exact(N)).position(|(a, b)| hit(a, b)),
                (Some(p), true) => bytes.rchunks_exact(N).zip(p.rchunks_exact(N)).position(|(a, b)| hit(a, b)),
                (None, false) => bytes.chunks_exact(N).position(|a| hit(a, value)),
                (None, true) => bytes.rchunks_exact(N).position(|a| hit(a, value)),
            }
            .map_or(t.count, |i| i + 1)
        }
        let n = match self.part {
            1 => run::<1>(self, bytes, peer, equal),
            2 => run::<2>(self, bytes, peer, equal),
            4 => run::<4>(self, bytes, peer, equal),
            _ => run::<8>(self, bytes, peer, equal),
        };
        let at = |i: usize| if self.backward { bytes.len() - (i + 1) * self.part } else { i * self.part };
        let last = self.word(&bytes[at(n - 1)..]);
        let mut done = Progress { count: n as u32, last, ..Progress::default() };
        done.extra[0] = peer.map_or(self.value, |p| self.word(&p[at(n - 1)..]));
        done
    }

    /// Every element of the span in guest order, one multiply-add each.
    fn fold_page(self, bytes: &[u8], f: Fold) -> Progress {
        fn run<const N: usize>(bytes: &[u8], backward: bool, f: Fold) -> ([u64; 2], u64) {
            let shift = 64 - 8 * N as u32;
            let element = |c: &[u8]| {
                let mut w = [0; 8];
                w[..N].copy_from_slice(&c[..N]);
                let a = u64::from_le_bytes(w);
                (if f.signed { ((a << shift) as i64 >> shift) as u64 } else { a }) & f.mask
            };
            let (mut before, mut acc, mut last) = (f.initial, f.initial, 0);
            let mut step = |e: u64| {
                before = acc;
                acc = acc.wrapping_mul(f.multiplier).wrapping_add(e);
                last = e;
            };
            if backward {
                bytes.rchunks_exact(N).for_each(|c| step(element(c)));
            } else {
                bytes.chunks_exact(N).for_each(|c| step(element(c)));
            }
            ([before, acc], last)
        }
        let (fold, _) = match self.part {
            1 => run::<1>(bytes, self.backward, f),
            2 => run::<2>(bytes, self.backward, f),
            4 => run::<4>(bytes, self.backward, f),
            _ => run::<8>(bytes, self.backward, f),
        };
        let edge = if self.backward { 0 } else { bytes.len() - self.part };
        Progress { count: self.count as u32, last: self.word(&bytes[edge..]), fold, ..Progress::default() }
    }

    /// A distinct page can be borrowed separately. A physical alias
    /// uses offset order within the one exclusive destination borrow.
    pub(crate) fn write(self, page: &mut [u8], separate: Option<&[u8]>) -> Progress {
        let dst = self.destination.unwrap();
        let out = self.span(dst);
        let len = out.len();
        let width = self.width;
        if let Some(src) = self.source {
            let input = self.span(src);
            let from = src as usize % PAGE;
            let to = dst as usize % PAGE;
            let distance = if self.backward { from.checked_sub(to) } else { to.checked_sub(from) };
            if let Some(other) = separate {
                page[out.clone()].copy_from_slice(&other[input]);
            } else if let Some(d) = distance.filter(|&d| d != 0 && d < len) {
                // Alternating loads and stores finish a word at a time.
                // The seed only needs to cover that atomic read, even
                // when the distance is smaller than the whole group.
                let unit = if self.alternating { self.part } else { width };
                if d >= unit {
                    expand(|r, w| page.copy_within(r, w), from, to, width, d, len, self.backward);
                } else {
                    // A partial overlap still reads a complete element before writing it.
                    for i in 0..len / unit {
                        let at = if self.backward { len - (i + 1) * unit } else { i * unit };
                        let start = input.start + at;
                        page.copy_within(start..start + unit, out.start + at);
                    }
                }
            } else {
                page.copy_within(input, out.start);
            }
        } else {
            let seed = &self.value.to_le_bytes()[..self.part];
            let bytes = &mut page[out.clone()];
            if self.ramp.is_some() {
                fn run<const N: usize>(t: Transfer, bytes: &mut [u8]) {
                    let store = |(i, c): (usize, &mut [u8])| c.copy_from_slice(&t.element(i).to_le_bytes()[..N]);
                    if t.backward { bytes.rchunks_exact_mut(N).enumerate().for_each(store) }
                    else { bytes.chunks_exact_mut(N).enumerate().for_each(store) }
                }
                match self.part {
                    1 => run::<1>(self, bytes),
                    2 => run::<2>(self, bytes),
                    4 => run::<4>(self, bytes),
                    _ => run::<8>(self, bytes),
                }
            } else if seed.iter().all(|&v| v == seed[0]) {
                bytes.fill(seed[0]);
            } else {
                bytes[..self.part].copy_from_slice(seed);
                let mut done = self.part;
                while done < len {
                    let take = done.min(len - done);
                    bytes.copy_within(..take, done);
                    done += take;
                }
            }
        }
        self.written(&page[out])
    }

    // Recover the last complete load from the committed store, even
    // for a write-only destination or an overwritten source.
    fn written(self, bytes: &[u8]) -> Progress {
        let offset = if self.backward { 0 } else { bytes.len() - self.width };
        let slot = |i: usize| {
            let pos = if self.backward { self.width - (i + 1) * self.part } else { i * self.part };
            self.word(&bytes[offset + pos..])
        };
        let mut done = Progress { count: self.count as u32, last: slot(0), ..Progress::default() };
        if self.source.is_some() {
            for i in 1..self.width / self.part {
                done.extra[i - 1] = slot(i);
            }
        }
        done
    }
}

impl Memory {
    /// Inside generated code only previously committed, ordinary pages
    /// can be borrowed. The call cannot install watches or change epochs.
    pub(crate) fn committed(&mut self, request: Transfer) -> Option<Progress> {
        let mut ram = self.word_pages.as_ref()?.0.borrow_mut();
        let src = match request.source {
            Some(a) => Some(ram.plain_page(a, READ)?),
            None => None,
        };
        if request.read_only() {
            // Two streams compared: the second is read as well.
            let peer = match request.destination {
                Some(a) => Some(ram.plain_page(a, READ)?),
                None => None,
            };
            return Some(request.read(ram.pages.data(src?), peer.map(|p| ram.pages.data(p))));
        }
        let to = ram.plain_page(request.destination?, WRITE)?;
        Some(ram.pages.transfer(request, to, src))
    }

    /// At most one unfinished group. Resolve exactly the reached operands
    /// before the first store. Paired words use the ordinary transfer. An
    /// unpaired load observes the stores only in an alternating stream.
    pub(crate) fn final_group(
        &mut self, req: Transfer, loads: usize, bytes: usize,
    ) -> Option<Progress> {
        let mut ram = self.word_pages.as_ref()?.0.borrow_mut();
        let reverse = req.backward && req.source.is_some();
        let range = |base: Option<u64>, len: usize, access| {
            let step = (req.count * req.width) as u64;
            let first = if req.backward { base?.wrapping_sub(step) } else { base?.wrapping_add(step) };
            let va = if reverse { first.wrapping_add((req.width - len) as u64) } else { first };
            let at = va as usize % PAGE;
            if at + len > PAGE { return None; }
            Some((ram.plain_page(va, access)?, at))
        };
        let read = loads * req.part;
        let input = if loads == 0 { None } else { Some(range(req.source, read, READ)?) };
        let output = if bytes == 0 { None } else { Some(range(req.destination, bytes, WRITE)?) };
        let pairs = if input.is_some() { bytes / req.part } else { 0 };
        let extras = |page: &[u8], lo: usize, done: &mut Progress| {
            for i in pairs..loads {
                let at = lo + (if reverse { loads - i - 1 } else { i }) * req.part;
                let word = req.word(&page[at..]);
                if i == 0 { done.last = word; } else { done.extra[i - 1] = word; }
            }
        };
        let mut done = Progress::default();
        if let Some((src, lo)) = input && !req.alternating {
            extras(ram.pages.data(src), lo, &mut done);
        }
        if let Some((dst, lo)) = output {
            let mut cut = req;
            cut.source = input.map(|(_, at)| (at + if reverse { read - bytes } else { 0 }) as u64);
            cut.destination = Some(lo as u64);
            cut.count = 1;
            cut.value = req.element(req.count);
            cut.width = bytes;
            cut.part = req.part.min(bytes);
            let written = ram.pages.transfer(cut, dst, input.map(|(i, _)| i));
            if pairs != 0 {
                done.last = written.last;
                done.extra[..pairs - 1].copy_from_slice(&written.extra[..pairs - 1]);
            }
        }
        if let Some((src, lo)) = input && req.alternating {
            extras(ram.pages.data(src), lo, &mut done);
        }
        Some(done)
    }

    /// Multiple virtual pages may alias a frame, and different frames can
    /// share one backing allocation. Use the resolved allocation and offsets;
    /// no temporary buffer, rereading through a guest VA, or raw pointer.
    fn copy_between_frames(&mut self, src_slot: u32, from: usize, dst_slot: u32, to: usize, len: usize) {
        let s = &self.frames[src_slot as usize];
        let d = &self.frames[dst_slot as usize];
        let (a, b) = (s.allocation, d.allocation);
        let (read, write) = (s.offset + from, d.offset + to);
        if a == b {
            self.allocations[a].write(read.max(write) + len).copy_within(read..read + len, write);
        } else {
            let (source, target) = if a < b {
                let (left, right) = self.allocations.split_at_mut(b);
                (&left[a], &mut right[0])
            } else {
                let (left, right) = self.allocations.split_at_mut(a);
                (&right[0], &mut left[b])
            };
            target.write(write + len)[write..].copy_from_slice(&source.read(read + len)[read..]);
        }
    }

    #[cfg(test)]
    pub(crate) fn repeated_move(
        &mut self,
        src: u64,
        dst: u64,
        width: usize,
        backward: bool,
        limit: u32,
        static_process: bool,
    ) -> Result<u32, u32> {
        self.transfer(
            Transfer::new(Some(src), Some(dst), width, backward, limit),
            static_process,
            &mut SpanIndex::new(1),
        )
        .map(|p| p.count)
    }

    /// Check only the pages needed to reach the existing promotion bound.
    /// This scheduling hint never reads, materializes, or pins guest memory.
    /// A later invocation must still authorize every span independently.
    pub(crate) fn stable_copy_prefix(&self, src: u64, dst: u64, bytes: u64, index: &SpanIndex) -> bool {
        if self.external.is_some() || self.lookup_slot.is_some() {
            return false;
        }
        let maps = self.maps.borrow();
        for (start, access) in [(src, READ), (dst, WRITE)] {
            let Some(end) = start.checked_add(bytes) else {
                return false;
            };
            let mut at = start;
            while at < end {
                let stop = (at | (PAGE as u64 - 1)).saturating_add(1).min(end);
                let Some(m) = maps.view(at >> 12) else {
                    return false;
                };
                if m.permissions & access == 0
                    || !m.ranges.iter().any(|r| r.start <= at && stop <= r.end.get())
                    || access == WRITE
                        && (m.permissions & EXECUTE != 0
                            || self.frames[m.frame.slot as usize].aliases != 1
                            || index.watches_frame(m.frame.slot))
                {
                    return false;
                }
                at = stop;
            }
        }
        true
    }

    /// Return the architectural scratch register without assuming the guest
    /// can read its destination. Later copies may already have overwritten
    /// the last source bytes, but the last whole store is still intact.
    pub(crate) fn copy_words(
        &mut self,
        src: u64,
        dst: u64,
        limit: u32,
        index: &mut SpanIndex,
    ) -> Option<(u32, u64)> {
        if src >= (1u64 << 47) || dst >= (1u64 << 47) {
            return None;
        }
        let progress =
            self.transfer(Transfer::new(Some(src), Some(dst), 8, false, limit), true, index).ok()?;
        Some((progress.count, progress.last))
    }

    /// Resolve every operand before the first effect. Neither a previous
    /// success nor an ordinary permission check grants the next request.
    pub(crate) fn transfer(
        &mut self,
        mut request: Transfer,
        static_process: bool,
        index: &mut SpanIndex,
    ) -> Result<Progress, u32> {
        if request.count == 0 || self.lookup_slot.is_some() {
            return Err(1);
        }
        if let Some(owner) = &self.external {
            return owner.transfer(request).ok_or(1);
        }
        let maps = self.maps.borrow();
        let read_only = request.read_only();
        let mut operand = |address: u64, access| {
            if address >= 1 << 47 {
                return Err(1u32);
            }
            let m = maps.view(address >> 12).ok_or(1u32)?;
            if m.permissions & access == 0 {
                return Err(1);
            }
            request.count = request.count.min(logical_elements(
                m.ranges,
                address,
                request.width,
                request.backward,
                static_process,
            ));
            if request.count == 0 {
                return Err(1);
            }
            Ok((m.frame.slot, m.permissions))
        };
        let input = request.source.map(|a| operand(a, READ)).transpose()?;
        if read_only {
            let peer = request.destination.map(|a| operand(a, READ)).transpose()?;
            return Ok(request.read(self.frame_bytes(input.unwrap().0), peer.map(|p| self.frame_bytes(p.0))));
        }
        let dst = request.destination.unwrap();
        let (slot, permissions) = operand(dst, WRITE)?;
        drop(maps);
        let alias = input.filter(|&(s, _)| s == slot);
        let known = 1 + u32::from(alias.is_some() && request.source.unwrap() >> 12 != dst >> 12);
        let len = request.count * request.width;
        if permissions & EXECUTE != 0
            || alias.is_some_and(|(_, p)| p & EXECUTE != 0)
            || self.frames[slot as usize].aliases != known
            || !index.advance_if_unwatched_frame(slot, len as u16)
        {
            return Err(request.count as u32);
        }
        if let Some((source, _)) = input.filter(|&(s, _)| s != slot) {
            let from = request.span(request.source.unwrap()).start;
            let out = request.span(dst);
            self.copy_between_frames(source, from, slot, out.start, len);
            return Ok(request.written(&self.frame_bytes(slot)[out]));
        }
        Ok(request.write(self.frame_bytes_mut(slot), None))
    }
}

#[cfg(test)]
#[path = "../../test/unit/mem/repeated.rs"]
mod tests;
