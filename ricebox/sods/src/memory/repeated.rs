//! Bounded copies between resident ordinary-RAM spans.
use super::{EXECUTE, Mapping, Memory, PAGE, READ, WRITE};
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
    map: &Mapping,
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
    if map.ranges.is_empty() {
        return if static_process { 0 } else { page };
    }
    let Some(first_end) = address.checked_add(width as u64) else {
        return 0;
    };
    map.ranges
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
                .bytes
                .copy_within(read..read + len, write);
        } else {
            let (source, target) = if a < b {
                let (left, right) = self.allocations.split_at_mut(b);
                (&left[a], &mut right[0])
            } else {
                let (left, right) = self.allocations.split_at_mut(a);
                (&right[0], &mut left[b])
            };
            target.bytes[write..write + len].copy_from_slice(&source.bytes[read..read + len]);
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
        // A host callback is an observable authorization per operand. External
        // maps may represent CoW, devices or shared writers. Never bypass them.
        if limit < 2 || self.external.is_some() || self.lookup_slot.is_some() {
            return Err(1);
        }
        let s_page = src >> 12;
        let d_page = dst >> 12;
        let (ss, ds, n) = {
            let maps = self.maps.borrow();
            let s = maps.get(&s_page).ok_or(1u32)?;
            let d = maps.get(&d_page).ok_or(1u32)?;
            if s.permissions & READ == 0 || d.permissions & WRITE == 0 {
                return Err(1);
            }
            // Preparation is permission and address coverage only. It is *not*
            // yet permission to do one big memmove on overlapping operands.
            let n = (limit as usize)
                .min(logical_elements(s, src, width, backward, static_process))
                .min(logical_elements(d, dst, width, backward, static_process));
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
        Ok(n as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disjoint_frame_allocations_copy_in_either_index_order() {
        use super::super::{READ, WRITE};
        use crate::cache::SpanIndex;
        for reverse_allocations in [false, true] {
            let mut m = Memory::default();
            let original: Vec<u8> = (0..PAGE).map(|i| (i * 3 + i / 7) as u8).collect();
            let (a, b) = if reverse_allocations {
                let dest = m.new_frame(&[0; PAGE]);
                (m.new_frame(&original), dest)
            } else {
                (m.new_frame(&original), m.new_frame(&[0; PAGE]))
            };
            let mut index = SpanIndex::new(16);
            m.map(0x1000, a, READ, &mut index).unwrap();
            m.map(0x2000, b, READ | WRITE, &mut index).unwrap();
            assert_eq!(m.repeated_move(0x1028, 0x2040, 4, true, 8, false), Ok(8));
            assert_eq!(&m.frame_bytes(b.slot)[36..68], &original[12..44]);
        }
    }
    #[test]
    fn physical_aliases_are_evidence_not_virtual_distance() {
        use super::super::{EXECUTE, Memory, READ, WRITE};
        use crate::cache::SpanIndex;
        let mut memory = Memory::default();
        let mut watches = SpanIndex::new(32);
        let seed: Vec<u8> = (0..PAGE).map(|i| (i * 19 + i / 7) as u8).collect();
        let frame = memory.new_frame(&seed);
        // Source VA is much higher, but destination lies five bytes ahead in the *same* frame.
        memory.map(0x9000, frame, READ, &mut watches).unwrap();
        memory
            .map(0x1000, frame, READ | WRITE, &mut watches)
            .unwrap();
        assert_eq!(
            memory.repeated_move(0x9010, 0x1015, 4, false, 32, false),
            Ok(32)
        );
        let mut expected = seed.clone();
        for i in 0..32 {
            let p = 16 + 4 * i;
            let v: [u8; 4] = expected[p..p + 4].try_into().unwrap();
            expected[p + 5..p + 9].copy_from_slice(&v);
        }
        assert_eq!(memory.frame_bytes(frame.slot), expected);
        // An executable third alias is not admitted, even if source and destination are R/RW.
        memory
            .map(0x5000, frame, READ | EXECUTE, &mut watches)
            .unwrap();
        let (_, source) = memory.fetch(0x5015).unwrap();
        let live = watches.insert(0x5015, 41, &[source]).unwrap();
        assert_eq!(
            memory.repeated_move(0x9010, 0x1015, 4, false, 32, false),
            Err(32)
        );
        assert_eq!(watches.get(live), Some(41));
        assert_eq!(memory.frame_bytes(frame.slot), expected);
        memory.write(0x1015, 1, 0x42, &mut watches).unwrap();
        assert_eq!(watches.get(live), None);
    }

    #[test]
    fn permissions_callback_and_logical_range_are_not_bulk_authority() {
        use super::super::{Memory, READ, WRITE};
        use crate::cache::SpanIndex;
        let mut mem = Memory::default();
        let mut index = SpanIndex::new(16);
        let frame = mem.new_frame(&[0; 4096]);
        mem.map(0x1000, frame, READ, &mut index).unwrap();
        assert_eq!(
            mem.repeated_move(0x1004, 0x1008, 4, false, 20, false),
            Err(1)
        );
        mem.protect(0x1000, READ | WRITE, &mut index).unwrap();
        assert_eq!(
            mem.repeated_move(0x1004, 0x1008, 4, false, 20, true),
            Err(1)
        );
        mem.address_range(0x1000, 16);
        assert_eq!(mem.repeated_move(0x1004, 0x1008, 4, false, 20, true), Ok(2));
        mem.address_hook(Some(42));
        assert_eq!(
            mem.repeated_move(0x1004, 0x1008, 4, false, 20, false),
            Err(1)
        );
    }
    #[test]
    fn unaligned_distance_has_eight_copies_not_256() {
        for back in [false, true] {
            let s: usize = if back { 2500 } else { 20 };
            let d = if back { s - 5 } else { s + 5 };
            let seed: Vec<u8> = (0..PAGE).map(|i| ((i * 23 + i / 7) & 255) as u8).collect();
            let mut observed = seed.clone();
            let mut reference = seed;
            for i in 0..256 {
                let (a, b) = if back {
                    (s - 4 * i, d - 4 * i)
                } else {
                    (s + 4 * i, d + 4 * i)
                };
                let src: [u8; 4] = reference[a..a + 4].try_into().unwrap();
                reference[b..b + 4].copy_from_slice(&src);
            }
            let mut work = Vec::new();
            expand(
                |read, write| {
                    assert!(read.end <= write || write + read.len() <= read.start);
                    work.push(read.len());
                    observed.copy_within(read, write);
                },
                s,
                d,
                4,
                5,
                1024,
                back,
            );
            assert_eq!(work, [5, 10, 20, 40, 80, 160, 320, 389]);
            assert_eq!(observed, reference);
        }
    }
}
