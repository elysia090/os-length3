//! One bounded, ordered stream of reads and/or writes. A request has no
//! authority until its owner resolves the operands for this invocation.
use super::{EXECUTE, LogicalRange, Memory, PAGE, READ, WRITE};
use crate::cache::SpanIndex;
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
    stop: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub count: u32,
    pub last: u64,
    /// Remaining words of the final group in guest order, or the
    /// second comparison operand. Only requested words are defined.
    pub extra: [u64; 7],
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
        Self { source, destination, width, backward, count, part, alternating, value: 0, stop: None }
    }
    pub(crate) fn fill(mut self, value: u64) -> Self {
        debug_assert!(self.source.is_none());
        self.value = value;
        self
    }
    pub(crate) fn until(mut self, value: u64, equal: bool) -> Self {
        debug_assert!(self.source.is_some() && self.width == self.part);
        self.value = value;
        self.stop = Some(equal);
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
        let mut i = if self.stop.is_some() { 0 } else { self.count - 1 };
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
                if d >= width {
                    expand(|r, w| page.copy_within(r, w), from, to, width, d, len, self.backward);
                } else {
                    // A partial overlap still reads a complete element before writing it.
                    let unit = if self.alternating { self.part } else { width };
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
            if seed.iter().all(|&v| v == seed[0]) {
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
    #[cfg(any(target_arch = "wasm32", test))]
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
    #[cfg(any(target_arch = "wasm32", test))]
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
        if request.count < 2 || self.lookup_slot.is_some() {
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
            if request.count < 2 {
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
#[path = "../../test/unit/memory/repeated.rs"]
mod tests;
