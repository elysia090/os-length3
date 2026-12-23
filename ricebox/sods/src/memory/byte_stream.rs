//! A forward pair of byte streams, confined to one non-reentrant owned-RAM
//! execution. The two permissions and their logical/page ends are independent.
//! Nothing is retained by Memory, a compiled module, or a subsequent run.
use super::{Fault, Memory, PAGE, READ, WRITE, repeated::logical_elements};
use crate::memory::index::SpanIndex;

#[derive(Clone, Copy)]
struct Part {
    allocation: usize,
    offset: usize,
    start: u64,
    bytes: usize,
}
impl Part {
    fn at(self, address: u64) -> Option<(usize, usize)> {
        let i = address.wrapping_sub(self.start);
        (i < self.bytes as u64).then(|| (self.offset + i as usize, self.bytes - i as usize))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    Exact,
    Fault(Fault),
}
pub(crate) enum Transfer {
    BeforeLoad(Miss),
    // A reached load committed, but no store; None means exhausted budget.
    Loaded(u8, Option<Miss>),
    Written { count: u32, last: u8 },
}
pub(crate) struct ByteStreams<'a> {
    memory: &'a mut Memory,
    index: &'a SpanIndex,
    logical: bool,
    read: Option<Part>,
    write: Option<Part>,
    #[cfg(test)]
    probes: [u32; 2],
}
impl Memory {
    pub(crate) fn byte_streams<'a>(
        &'a mut self,
        index: &'a SpanIndex,
        logical: bool,
    ) -> Option<ByteStreams<'a>> {
        // An external owner/hook is allowed to observe each operand, unlike a
        // borrow of our own backing. It must never be replaced by a page lease.
        if self.external.is_some() || self.lookup_slot.is_some() {
            return None;
        }
        Some(ByteStreams {
            memory: self,
            index,
            logical,
            read: None,
            write: None,
            #[cfg(test)]
            probes: [0; 2],
        })
    }
}
impl ByteStreams<'_> {
    fn part(&mut self, address: u64, access: u8) -> Result<(usize, usize, usize), Miss> {
        let cache = if access == READ {
            &mut self.read
        } else {
            &mut self.write
        };
        if let Some(p) = *cache
            && let Some((offset, remain)) = p.at(address)
        {
            return Ok((p.allocation, offset, remain));
        }
        #[cfg(test)]
        {
            self.probes[usize::from(access == WRITE)] += 1;
        }
        let maps = self.memory.maps.borrow();
        let fail = |present| {
            Miss::Fault(Fault {
                address,
                access,
                present,
            })
        };
        let m = maps.view(address >> 12).ok_or_else(|| fail(false))?;
        if m.permissions & access != access {
            return Err(fail(true));
        }
        // No called code, callback, remapping or new code admission can
        // intervene while the exclusive Memory/immutable SpanIndex are held.
        // Physical identity covers all virtual aliases. An unknown logical
        // extent is not a guest fault: resident mode keeps its normal contract.
        if access == WRITE
            && (m.permissions & super::EXECUTE != 0 || self.index.watches_frame(m.frame.slot))
        {
            return Err(Miss::Exact);
        }
        let bytes = logical_elements(m.ranges, address, 1, false, self.logical);
        if bytes == 0 {
            return Err(Miss::Exact);
        }
        let offset = m.offset + (address as usize & (PAGE - 1));
        *cache = Some(Part {
            allocation: m.allocation,
            offset,
            start: address,
            bytes,
        });
        Ok((m.allocation, offset, bytes))
    }
    // Stop on the first NUL regardless of a large budget. A permitted byte
    // may be read and stored before any fault at a later byte. For physical
    // aliases every store precedes the next load, even for one-byte overlaps.
    pub(crate) fn transfer(&mut self, source: u64, destination: u64, budget: u32) -> Transfer {
        debug_assert!(budget > 0);
        let (a, src, r) = match self.part(source, READ) {
            Ok(x) => x,
            Err(e) => return Transfer::BeforeLoad(e),
        };
        if budget == 1 {
            return Transfer::Loaded(self.memory.allocations[a].read(src + 1)[src], None);
        }
        let (b, dst, w) = match self.part(destination, WRITE) {
            Ok(x) => x,
            Err(e) => return Transfer::Loaded(self.memory.allocations[a].read(src + 1)[src], Some(e)),
        };
        let n = r.min(w).min((budget / 6).max(1) as usize);
        fn copy_until(n: usize, mut step: impl FnMut(usize) -> u8) -> Transfer {
            let mut last = 0;
            for i in 0..n {
                last = step(i);
                if last == 0 {
                    return Transfer::Written {
                        count: (i + 1) as u32,
                        last,
                    };
                }
            }
            Transfer::Written {
                count: n as u32,
                last,
            }
        }
        let allocations = &mut self.memory.allocations;
        if a == b {
            let data = allocations[a].write(src.max(dst) + n);
            copy_until(n, |i| {
                let v = data[src + i];
                data[dst + i] = v;
                v
            })
        } else {
            let (read, write) = if a < b {
                let (x, y) = allocations.split_at_mut(b);
                (x[a].read(src + n), y[0].write(dst + n))
            } else {
                let (x, y) = allocations.split_at_mut(a);
                (y[0].read(src + n), x[b].write(dst + n))
            };
            copy_until(n, |i| {
                let v = read[src + i];
                write[dst + i] = v;
                v
            })
        }
    }
}
#[cfg(test)]
#[path = "../../test/unit/memory/byte_stream.rs"]
mod tests;
