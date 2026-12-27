//! Promotion is a scheduling policy, not a timing lower bound. Many short
//! invocations do not imply a profitable run. Exit checks use the destinations since each entry.
use crate::mem::index::IdImage;
mod exits;
mod reached;
pub(crate) use reached::ReachedLap;
// Scheduling policy, measured in retired work. Demand accumulates
// across entries, but many short calls alone cannot earn a translation.
pub(crate) const COLD_WORK: u64 = 4096;
const MIN_STREAK: u64 = 128;
// Require average work per entry above this floor. Four uninterrupted
// review windows override a poor average from earlier short invocations.
const SHORT_ENTRY_WORK: u64 = 32;
const LONG_STREAK: u64 = 4 * MIN_STREAK;
use exits::ActiveLoops;

#[derive(Clone, Copy, Debug)]
struct Profile {
    header: u64,
    backedge: u64,
    total: u64,
    entries: u64,
    streak: u64,
    last_retired: u64,
    since: u64,
    requested: bool,
    deferred: Option<usize>,
    reconsider: bool,
}

pub(crate) struct LoopReturn {
    // One chance to bind a short, frequently re-entered loop.
    pub(crate) recurring: bool,
    pub(crate) ordinary: bool,
    pub(crate) first: bool,
    pub(crate) evaluate_reached: bool,
    pub(crate) review: bool,
    entered: bool,
    profile: usize,
}

pub struct HotLoops {
    base: u64,
    index: IdImage,
    profiles: Vec<Profile>,
    active: ActiveLoops,
    cold_work: u64,
    reached: reached::PendingLaps,
}
impl HotLoops {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            index: IdImage::new(length),
            profiles: Vec::new(),
            active: ActiveLoops::default(),
            cold_work: COLD_WORK,
            reached: reached::PendingLaps::default(),
        }
    }
    /// A forecast can advance an existing promotion opportunity, never
    /// supply credit to the measured counter or a future owner.
    pub(crate) fn initial_demand(&self, estimate: u64) -> bool {
        estimate >= self.cold_work
    }
    #[inline]
    pub(crate) fn observes(&self, pc: u64, target: u64) -> bool {
        target <= pc || !self.active.is_empty()
    }

    pub fn branch(&mut self, pc: u64, target: u64, taken: bool, retired: u64) -> bool {
        self.observe_branch(pc, target, taken, retired).is_some_and(|r| r.ordinary)
    }

    pub(crate) fn observe_branch(
        &mut self, pc: u64, target: u64, taken: bool, retired: u64,
    ) -> Option<LoopReturn> {
        self.active.transfer(if taken { target } else { pc.saturating_add(1) });
        if target > pc {
            return None;
        }
        let offset = pc
            .checked_sub(self.base)
            .and_then(|n| u32::try_from(n).ok())?;
        let mut first = false;
        let id = if let Some(id) = self.index.get(offset) {
            id
        } else {
            if !taken {
                return None;
            }
            let id = self.profiles.len() as u32;
            if !self.index.set(offset, id) {
                return None;
            }
            { first = true; }
            self.profiles.push(Profile {
                header: target,
                backedge: pc,
                total: 0,
                entries: 0,
                streak: 0,
                last_retired: retired,
                since: 0,
                requested: false,
                deferred: None,
                reconsider: false,
            });
            id
        };
        let p = &mut self.profiles[id as usize];
        if !taken {
            // Also end a backedge at u64::MAX, where pc+1 saturates.
            p.since = 0;
            return None;
        }
        // A call or side exit ends a streak, not the cost of reviewing
        // the same body. Allow one discovery per retired-work window.
        // A completed transfer can still request its next page directly.
        let review = p.entries == 0 || retired / MIN_STREAK != p.last_retired / MIN_STREAK;
        if !self.active.contains(p) {
            self.active.activate(p);
            p.entries = p.entries.saturating_add(1);
            p.last_retired = retired;
            p.streak = 0;
            let evaluate_reached = first || p.reconsider || p.deferred.is_some();
            return Some(LoopReturn {
                recurring: false,
                ordinary: false,
                first,
                evaluate_reached,
                review,
                entered: true,
                profile: id as usize,
            });
        }
        let work = retired.saturating_sub(p.last_retired);
        p.last_retired = retired;
        let prior = p.total;
        p.total = p.total.saturating_add(work);
        p.streak = p.streak.saturating_add(work);
        let sustained = p.total / p.entries.max(1) > SHORT_ENTRY_WORK || p.streak >= LONG_STREAK;
        let ordinary = !p.requested && p.total >= self.cold_work && p.streak >= MIN_STREAK && sustained;
        if ordinary {
            p.requested = true;
        }
        let evaluate_reached = p.deferred.is_some_and(|slot|
            self.reached.charge_return(slot, work) >= self.cold_work);
        Some(LoopReturn {
            recurring: prior < self.cold_work && p.total >= self.cold_work && !ordinary,
            ordinary,
            first,
            evaluate_reached,
            review,
            entered: false,
            profile: id as usize,
        })
    }
    pub(crate) fn recycle(mut self, base: u64) -> Self {
        self.index.recycle();
        self.profiles.clear();
        Self { index: self.index, profiles: self.profiles, ..Self::new(base, u32::MAX) }
    }

    #[inline]
    pub fn leave(&mut self) {
        self.active.clear();
    }
}
