//! A streak survives exactly while every destination since its entry lies
//! between its saved header and backedge. Intersect the two inequalities
//! lazily. A transfer never needs to enumerate the loops that just exited.
use super::Profile;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct Level {
    // Every endpoint <= bound admitted since this ticket passed this side.
    bound: u64,
    since: u64,
}

#[derive(Default)]
struct Side {
    // Strictly increasing in both fields. The first covering bound gives
    // the oldest ticket which is still valid for that endpoint.
    levels: Vec<Level>,
    // Round down only to actual profile endpoints. Otherwise a sequence
    // of different destinations could grow the stack without new profiles.
    endpoints: BTreeSet<u64>,
}

impl Side {
    fn enter(&mut self, key: u64, since: u64, fresh: bool) {
        if fresh { self.endpoints.insert(key); }
        if self.levels.last().is_none_or(|l| key > l.bound) {
            self.levels.push(Level { bound: key, since });
        }
    }

    fn admits(&self, key: u64, since: u64) -> bool {
        let Some(top) = self.levels.last() else { return false };
        if key > top.bound { return false; }
        if since >= top.since { return true; }
        let i = self.levels.partition_point(|l| l.bound < key);
        self.levels[i].since <= since
    }

    fn limit(&mut self, bound: u64) {
        if self.levels.last().is_none_or(|l| l.bound <= bound) { return; }
        // Lower every larger bound to this destination. They now have
        // one common value and the oldest of their original tickets.
        let n = self.levels.partition_point(|l| l.bound <= bound);
        let since = self.levels[n].since;
        self.levels.truncate(n);
        if n != 0 && self.levels[n - 1].bound == bound { return; }
        if let Some(&key) = self.endpoints.range(..=bound).next_back() {
            self.enter(key, since, false);
        }
    }
}

/// A forward transfer can skip the observer when the frontiers are empty.
/// The outer bounds can overestimate coverage after a partial exit. Only
/// the exact pair of ticket tests below can award work to a profile.
#[derive(Default)]
pub(super) struct ActiveLoops {
    header: Side,
    end: Side,
    ticket: u64,
    // Entries newer than this have seen no restrictive transfer.
    last_cut: u64,
    lo: u64,
    hi: u64,
}

impl ActiveLoops {
    pub(super) fn is_empty(&self) -> bool { self.header.levels.is_empty() }

    #[inline]
    pub(super) fn contains(&self, p: &Profile) -> bool {
        if p.since > self.last_cut { return true; }
        p.since != 0 && self.header.admits(p.header, p.since) && self.end.admits(!p.backedge, p.since)
    }

    pub(super) fn activate(&mut self, p: &mut Profile) {
        if self.is_empty() {
            self.lo = p.header;
            self.hi = p.backedge;
        } else {
            self.lo = self.lo.min(p.header);
            self.hi = self.hi.max(p.backedge);
        }
        self.ticket = self.ticket.checked_add(1).expect("exhausted loop tickets");
        p.since = self.ticket;
        self.header.enter(p.header, p.since, p.entries == 0);
        self.end.enter(!p.backedge, p.since, p.entries == 0);
    }

    #[inline]
    pub(super) fn transfer(&mut self, destination: u64) {
        let Some(header) = self.header.levels.last() else { return };
        if header.bound <= destination && self.end.levels.last().is_some_and(|e| e.bound <= !destination) {
            return;
        }
        self.restrict(destination);
    }

    fn restrict(&mut self, destination: u64) {
        if destination < self.lo || destination > self.hi {
            self.clear();
            return;
        }
        self.last_cut = self.ticket;
        self.header.limit(destination);
        self.end.limit(!destination);
    }

    pub(super) fn clear(&mut self) {
        // Level has no destructor. Reset just the two lengths. A later
        // activation must use a newer ticket, even for the same endpoint.
        self.last_cut = self.ticket;
        self.header.levels.clear();
        self.end.levels.clear();
    }
}

#[cfg(test)]
#[path = "../../../test/unit/execution/loop_observation/exits.rs"]
mod tests;
