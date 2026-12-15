//! Bounded copies between resident ordinary-RAM spans.
use super::{EXECUTE, LogicalRange, Memory, PAGE, READ, WRITE};
use crate::cache::SpanIndex;
use std::rc::Rc;
use std::ops::Range;

fn page_elements(address: u64, width: usize, backward: bool) -> usize {
    let off = address as usize & (PAGE - 1);
    if off + width > PAGE {
        return 0;
    }
    if backward {
        off / width + 1
    } else {
        (PAGE - off) / width
    }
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

impl Memory {
    /// Multiple virtual pages may alias a frame, and different frames can
    /// share one backing allocation. Use the resolved allocation and offsets;
    /// no temporary buffer, rereading through a guest VA, or raw pointer.
    fn copy_between_frames(
        &mut self,
        src_slot: u32,
        from: usize,
        dst_slot: u32,
        to: usize,
        len: usize,
    ) {
        let s = &self.frames[src_slot as usize];
        let d = &self.frames[dst_slot as usize];
        let (a, b) = (s.allocation, d.allocation);
        let (read, write) = (s.offset + from, d.offset + to);
        if a == b {
            self.allocations[a]
                .write(read.max(write) + len)
                .copy_within(read..read + len, write);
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

    pub(crate) fn repeated_move(
        &mut self,
        src: u64,
        dst: u64,
        width: usize,
        backward: bool,
        limit: u32,
        static_process: bool,
    ) -> Result<u32, u32> {
        self.move_span(src, dst, width, backward, limit, static_process, None)
            .map(|(count, _, _)| count)
    }

    /// Check only the pages needed to reach the existing promotion bound.
    /// This scheduling hint never reads, materializes, or pins guest memory.
    /// A later invocation must still authorize every span independently.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn stable_copy_prefix(
        &self, src: u64, dst: u64, bytes: u64, index: &SpanIndex,
    ) -> bool {
        if self.external.is_some() || self.lookup_slot.is_some() {
            return false;
        }
        let maps = self.maps.borrow();
        for (start, access) in [(src, READ), (dst, WRITE)] {
            let Some(end) = start.checked_add(bytes) else { return false };
            let mut at = start;
            while at < end {
                let stop = (at | (PAGE as u64 - 1)).saturating_add(1).min(end);
                let Some(m) = maps.view(at >> 12) else { return false };
                if m.permissions & access == 0
                    || !m.ranges.iter().any(|r| r.start <= at && stop <= r.end.get())
                    || access == WRITE && (m.permissions & EXECUTE != 0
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
        &mut self, src: u64, dst: u64, limit: u32, index: &mut SpanIndex,
    ) -> Option<(u32, u64)> {
        if src >= (1u64 << 47) || dst >= (1u64 << 47) {
            return None;
        }
        let (count, slot, end) = self.move_span(src, dst, 8, false, limit, true, Some(index)).ok()?;
        let frame = &self.frames[slot as usize];
        let end = frame.offset + end;
        let bytes = self.allocations[frame.allocation].read(end);
        Some((count, u64::from_le_bytes(bytes[end - 8..end].try_into().unwrap())))
    }

    fn move_span(
        &mut self, src: u64, dst: u64, width: usize, backward: bool,
        limit: u32, static_process: bool, index: Option<&mut SpanIndex>,
    ) -> Result<(u32, u32, usize), u32> {
        // A host callback is an observable authorization per operand. External
        // maps may represent CoW, devices or shared writers. Never bypass them.
        if limit < 2 || self.external.is_some() || self.lookup_slot.is_some() {
            return Err(1);
        }
        let s_page = src >> 12;
        let d_page = dst >> 12;
        let (ss, ds, n) = {
            let maps = self.maps.borrow();
            let s = maps.view(s_page).ok_or(1u32)?;
            let d = maps.view(d_page).ok_or(1u32)?;
            if s.permissions & READ == 0 || d.permissions & WRITE == 0 {
                return Err(1);
            }
            // Preparation is permission and address coverage only. It is *not*
            // yet permission to do one big memmove on overlapping operands.
            let n = (limit as usize)
                .min(logical_elements(s.ranges, src, width, backward, static_process))
                .min(logical_elements(d.ranges, dst, width, backward, static_process));
            if n < 2 {
                return Err(1);
            }
            let same = s.frame == d.frame;
            let known_aliases = 1 + u32::from(same && s_page != d_page);
            // Every alias of the destination must be one of the observed
            // non-executable mappings. Changing or dropping an executable
            // mapping synchronously revokes its instruction subscriptions.
            if d.permissions & EXECUTE != 0
                || (same && s.permissions & EXECUTE != 0)
                || self.frames[d.frame.slot as usize].aliases != known_aliases
            {
                return Err(n as u32);
            }
            (s.frame.slot, d.frame.slot, n)
        };
        let from = src as usize & (PAGE - 1);
        let to = dst as usize & (PAGE - 1);
        let len = n * width;
        let low = |start| if backward { start + width - len } else { start };
        // Explicit stores retain the same byte epochs as Memory::write.
        // A watched destination must use the precise per-store path.
        if index.is_some_and(|i| !i.advance_if_unwatched_frame(ds, len as u16)) {
            return Err(n as u32);
        }
        if ss != ds {
            self.copy_between_frames(ss, low(from), ds, low(to), len);
        } else {
            let frame = self.frame_bytes_mut(ds);
            let distance = if backward {
                from.checked_sub(to)
            } else {
                to.checked_sub(from)
            };
            match distance {
                // Destination behind source (or disjoint): no earlier guest
                // store supplies a later read. One snapshot is equivalent.
                None | Some(0) => frame.copy_within(low(from)..low(from) + len, low(to)),
                Some(d) if d >= len => frame.copy_within(low(from)..low(from) + len, low(to)),
                Some(d) if d >= width => expand(
                    |r, w| frame.copy_within(r, w),
                    from,
                    to,
                    width,
                    d,
                    len,
                    backward,
                ),
                // Read the complete element before writing *any* of it. The
                // page check is shared, not the byte-periodicity assumption.
                Some(_) => {
                    for i in 0..n {
                        let (r, w) = if backward {
                            (from - i * width, to - i * width)
                        } else {
                            (from + i * width, to + i * width)
                        };
                        frame.copy_within(r..r + width, w);
                    }
                }
            }
        }
        Ok((n as u32, ds, low(to) + len))
    }
}

#[cfg(test)]
#[path = "../../test/unit/memory/repeated.rs"]
mod tests;
