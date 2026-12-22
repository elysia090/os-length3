//! Checked copy bounds for a stopped userspace syscall. They do not alter
//! the CPU's page permissions or the resident Linux syscall implementation.
use super::{Memory, run_bytes};

impl Memory {
    /// A ticket can borrow bytes from one declared guest interval at a time.
    /// Physical backing need not be contiguous: the eventual copy visits pages.
    pub(crate) fn ticket_prefix(&self, address: u64, length: usize, access: u8) -> usize {
        if self.is_external() {
            return self.prefix(address, length, access);
        }
        if length == 0 {
            return 0;
        }
        let maps = self.maps.borrow();
        let Some((first, through)) = maps.run(address >> 12, access) else { return 0 };
        if first.permissions & access != access {
            return 0;
        }
        let mut best = 0;
        for range in first.ranges {
            if range.start > address || range.end.get() <= address {
                continue;
            }
            let limit = (range.end.get() - address).min(length as u64) as usize;
            if limit <= best {
                continue;
            }
            let mut done = run_bytes(address, through, limit);
            while done < limit {
                let page = (address + done as u64) >> 12;
                let Some((next, end)) = maps.run(page, access) else { break };
                if next.permissions & access != access || !next.ranges.iter().any(|r| r.id == range.id) {
                    break;
                }
                done += run_bytes(address + done as u64, end, limit - done);
            }
            best = best.max(done);
            if best == length {
                break;
            }
        }
        best
    }

    /// An external owner checks its own read/write operation. Do not issue
    /// a second, independently observable permission callback in that case.
    pub(crate) fn ticket_allows_copy(&self, address: u64, length: usize, access: u8) -> bool {
        self.is_external() || self.ticket_prefix(address, length, access) == length
    }
}
