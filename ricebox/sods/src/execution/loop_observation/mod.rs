//! Promotion is a scheduling policy, not a timing lower bound. Many short
//! invocations do not imply a profitable run. Only active loops need resetting.
use crate::cache::IdImage;
mod exits;
#[cfg(target_arch = "wasm32")]
mod reached;
#[cfg(target_arch = "wasm32")]
pub(crate) use reached::ReachedLap;
pub(crate) const COLD_WORK: u64 = 4096;
const MIN_STREAK: u64 = 128;
use exits::ActiveLoops;

#[derive(Clone, Copy, Debug)]
struct Profile {
    header: u64,
    backedge: u64,
    total: u64,
    entries: u64,
    streak: u64,
    last_retired: u64,
    active: Option<usize>,
    requested: bool,
    #[cfg(target_arch = "wasm32")]
    deferred: Option<usize>,
    #[cfg(target_arch = "wasm32")]
    reconsider: bool,
}

pub(crate) struct LoopReturn {
    pub(crate) ordinary: bool,
    #[cfg(target_arch = "wasm32")]
    pub(crate) first: bool,
    #[cfg(target_arch = "wasm32")]
    pub(crate) evaluate_reached: bool,
    pub(crate) review: bool,
    #[cfg(target_arch = "wasm32")]
    entered: bool,
    #[cfg(target_arch = "wasm32")]
    profile: usize,
}

pub struct HotLoops {
    base: u64,
    index: IdImage,
    profiles: Vec<Profile>,
    active: ActiveLoops,
    cold_work: u64,
    #[cfg(target_arch = "wasm32")]
    reached: reached::PendingLaps,
}
impl HotLoops {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            index: IdImage::new(length),
            profiles: Vec::new(),
            active: ActiveLoops::new(),
            cold_work: COLD_WORK,
            #[cfg(target_arch = "wasm32")]
            reached: reached::PendingLaps::default(),
        }
    }
    // Retain storage, never credit or pending work from another window.
    pub(crate) fn restart(&mut self, base: u64, length: u32) {
        let mut profiles = std::mem::take(&mut self.profiles);
        profiles.clear();
        *self = Self { profiles, ..Self::new(base, length) };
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
        self.active.transfer(
            &mut self.profiles,
            if taken { target } else { pc.saturating_add(1) },
        );
        if target > pc {
            return None;
        }
        let offset = pc
            .checked_sub(self.base)
            .and_then(|n| u32::try_from(n).ok())?;
        #[cfg(target_arch = "wasm32")]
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
            #[cfg(target_arch = "wasm32")]
            { first = true; }
            self.profiles.push(Profile {
                header: target,
                backedge: pc,
                total: 0,
                entries: 0,
                streak: 0,
                last_retired: retired,
                active: None,
                requested: false,
                #[cfg(target_arch = "wasm32")]
                deferred: None,
                #[cfg(target_arch = "wasm32")]
                reconsider: false,
            });
            id
        };
        if !taken {
            self.active.deactivate(&mut self.profiles, id);
            return None;
        }
        let p = &mut self.profiles[id as usize];
        // A call or side exit ends a streak, not the cost of reviewing
        // the same body. Allow one discovery per retired-work window.
        // A completed transfer can still request its next page directly.
        let review = p.entries == 0 || retired / MIN_STREAK != p.last_retired / MIN_STREAK;
        if p.active.is_none() {
            p.entries = p.entries.saturating_add(1);
            p.last_retired = retired;
            p.streak = 0;
            #[cfg(target_arch = "wasm32")]
            let evaluate_reached = first || p.reconsider || p.deferred.is_some();
            self.active.activate(&mut self.profiles, id);
            return Some(LoopReturn {
                ordinary: false,
                #[cfg(target_arch = "wasm32")]
                first,
                #[cfg(target_arch = "wasm32")]
                evaluate_reached,
                review,
                #[cfg(target_arch = "wasm32")]
                entered: true,
                #[cfg(target_arch = "wasm32")]
                profile: id as usize,
            });
        }
        let work = retired.saturating_sub(p.last_retired);
        p.last_retired = retired;
        p.total = p.total.saturating_add(work);
        p.streak = p.streak.saturating_add(work);
        let sustained = p.total / p.entries.max(1) > 32 || p.streak >= 4 * MIN_STREAK;
        let ordinary = !p.requested && p.total >= self.cold_work && p.streak >= MIN_STREAK && sustained;
        if ordinary {
            p.requested = true;
        }
        #[cfg(target_arch = "wasm32")]
        let evaluate_reached = p.deferred.is_some_and(|slot|
            self.reached.charge_return(slot, work) >= self.cold_work);
        Some(LoopReturn {
            ordinary,
            #[cfg(target_arch = "wasm32")]
            first,
            #[cfg(target_arch = "wasm32")]
            evaluate_reached,
            review,
            #[cfg(target_arch = "wasm32")]
            entered: false,
            #[cfg(target_arch = "wasm32")]
            profile: id as usize,
        })
    }
    #[inline]
    pub fn leave(&mut self) {
        if !self.active.is_empty() {
            self.clear_active();
        }
    }

    #[inline(never)]
    fn clear_active(&mut self) {
        self.active.clear(&mut self.profiles);
    }
}
