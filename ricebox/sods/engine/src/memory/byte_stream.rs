//! A forward pair of byte streams, confined to one non-reentrant owned-RAM
//! execution. The two permissions and their logical/page ends are independent.
//! Nothing is retained by Memory, a compiled module, or a subsequent run.
use super::{Fault, Memory, PAGE, READ, WRITE, repeated::logical_elements};
use crate::cache::SpanIndex;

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
        let m = maps.get(&(address >> 12)).ok_or_else(|| fail(false))?;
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
        let bytes = logical_elements(m, address, 1, false, self.logical);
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
            return Transfer::Loaded(self.memory.allocations[a].bytes[src], None);
        }
        let (b, dst, w) = match self.part(destination, WRITE) {
            Ok(x) => x,
            Err(e) => return Transfer::Loaded(self.memory.allocations[a].bytes[src], Some(e)),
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
            let data = &mut allocations[a].bytes;
            copy_until(n, |i| {
                let v = data[src + i];
                data[dst + i] = v;
                v
            })
        } else {
            let (read, write) = if a < b {
                let (x, y) = allocations.split_at_mut(b);
                (&x[a].bytes, &mut y[0].bytes)
            } else {
                let (x, y) = allocations.split_at_mut(a);
                (&y[0].bytes, &mut x[b].bytes)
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
mod tests {
    use super::*;
    use crate::memory::{EXECUTE, READ, WRITE};
    fn fixture(perm: u8) -> (Memory, SpanIndex) {
        let mut m = Memory::default();
        let mut x = SpanIndex::new(16);
        let a = m.new_frame(&vec![42; PAGE]);
        let b = m.new_frame(&[]);
        m.map(0x1000, a, READ, &mut x).unwrap();
        m.map(0x2000, b, perm, &mut x).unwrap();
        (m, x)
    }
    #[test]
    fn stream_acquires_only_reached_operand_and_never_retries_a_known_page_fault() {
        let (mut m, x) = fixture(READ);
        let mut v = m.byte_streams(&x, false).unwrap();
        assert!(matches!(
            v.transfer(0x1000, 0x2000, 1),
            Transfer::Loaded(42, None)
        ));
        assert_eq!(v.probes, [1, 0]);
        assert!(matches!(
            v.transfer(0x1000, 0x2000, 2),
            Transfer::Loaded(
                42,
                Some(Miss::Fault(Fault {
                    address: 0x2000,
                    access: WRITE,
                    present: true
                }))
            )
        ));
        assert_eq!(v.probes, [1, 1]);
        assert!(matches!(
            v.transfer(0, 0x2000, 6),
            Transfer::BeforeLoad(Miss::Fault(Fault {
                address: 0,
                access: READ,
                present: false
            }))
        ));
        assert_eq!(v.probes, [2, 1]);
    }
    #[test]
    fn independent_page_and_reservation_ends_keep_the_other_stream() {
        let (mut m, mut x) = fixture(READ | WRITE);
        let s2 = m.new_frame(&vec![43; PAGE]);
        let d2 = m.new_frame(&[]);
        m.map(0x3000, s2, READ, &mut x).unwrap();
        m.map(0x4000, d2, WRITE, &mut x).unwrap();
        m.address_range(0x1ff0, 5);
        m.address_range(0x2fe0, 19);
        let mut v = m.byte_streams(&x, true).unwrap();
        assert!(matches!(
            v.transfer(0x1ff0, 0x2fe0, 96),
            Transfer::Written { count: 5, last: 42 }
        ));
        assert!(matches!(
            v.transfer(0x1ff5, 0x2fe5, 66),
            Transfer::BeforeLoad(Miss::Exact)
        ));
        assert_eq!(v.probes, [2, 1]); // unknown range, not an invented guest fault
        drop(v);
        m.address_range(0x1ff5, 11);
        m.address_range(0x3000, 4096);
        m.address_range(0x4000, 4096);
        let mut v = m.byte_streams(&x, true).unwrap();
        assert!(matches!(
            v.transfer(0x1ff5, 0x2fe5, 66),
            Transfer::Written { count: 11, .. }
        ));
        assert!(matches!(
            v.transfer(0x3000, 0x2ff0, 96),
            Transfer::Written { count: 3, .. }
        ));
        assert_eq!(v.probes, [2, 1]); // changing read page does not reacquire write
        assert!(matches!(
            v.transfer(0x3003, 0x4000, 96),
            Transfer::Written { count: 16, .. }
        ));
        assert_eq!(v.probes, [2, 2]);
    }
    #[test]
    fn ending_the_run_reacquires_even_the_same_virtual_addresses() {
        let (mut m, mut idx) = fixture(READ | WRITE);
        {
            let mut stream = m.byte_streams(&idx, false).unwrap();
            for off in (0..2048).step_by(32) {
                assert!(matches!(
                    stream.transfer(0x1000 + off, 0x2000 + off, 192),
                    Transfer::Written {
                        count: 32,
                        last: 42
                    }
                ));
            }
            assert_eq!(stream.probes, [1, 1]);
        }
        // A new run sees new physical bytes at the same VA and no W permission.
        let new_source = m.new_frame(&[0x97]);
        let readonly = m.new_frame(&[0xa5]);
        m.map(0x1000, new_source, READ, &mut idx).unwrap();
        m.map(0x2000, readonly, READ, &mut idx).unwrap();
        {
            let mut stream = m.byte_streams(&idx, false).unwrap();
            assert!(matches!(
                stream.transfer(0x1000, 0x2000, 6),
                Transfer::Loaded(
                    0x97,
                    Some(Miss::Fault(Fault {
                        address: 0x2000,
                        access: WRITE,
                        present: true
                    }))
                )
            ));
            assert_eq!(stream.probes, [1, 1]);
        }
        assert_eq!(m.read(0x2000, 1).unwrap(), 0xa5);
    }
    #[test]
    fn physical_alias_order_and_executable_observation_are_not_virtual_permissions() {
        let (mut m, mut x) = fixture(READ | WRITE);
        let alias = m.new_frame(&[0x83, 0, 0xaa, 0xcc]);
        m.map(0x8000, alias, READ, &mut x).unwrap();
        m.map(0x9000, alias, WRITE, &mut x).unwrap();
        {
            let mut v = m.byte_streams(&x, false).unwrap();
            assert!(matches!(
                v.transfer(0x8000, 0x9001, 18),
                Transfer::Written {
                    count: 3,
                    last: 0x83
                }
            ));
        }
        assert_eq!(m.read(0x8000, 4).unwrap(), 0x83838383);
        m.map(0xa000, alias, READ | EXECUTE, &mut x).unwrap();
        let (_, source) = m.fetch(0xa003).unwrap();
        let h = x.insert(0xa003, 37, &[source]).unwrap();
        {
            let mut v = m.byte_streams(&x, false).unwrap();
            assert!(matches!(
                v.transfer(0x8000, 0x9003, 6),
                Transfer::Loaded(0x83, Some(Miss::Exact))
            ));
        }
        assert_eq!(x.get(h), Some(37));
        m.write(0x9003, 1, 0x73, &mut x).unwrap();
        assert_eq!(x.get(h), None);
        m.address_hook(Some(2));
        assert!(m.byte_streams(&x, false).is_none());
    }
}
