//! Promotion is a scheduling policy, not a timing lower bound. Many short
//! invocations do not imply a profitable run. Only active loops need resetting.
use crate::cache::RelImage;
mod exits;
pub(crate) const COLD_WORK: u64 = 4096;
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
}
pub struct HotLoops {
    base: u64,
    index: RelImage<u32>,
    profiles: Vec<Profile>,
    active: ActiveLoops,
    cold_work: u64,
    min_streak: u64,
}
impl HotLoops {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            index: RelImage::new_adaptive(length),
            profiles: Vec::new(),
            active: ActiveLoops::new(),
            cold_work: COLD_WORK,
            min_streak: 128,
        }
    }
    /// A forecast can advance an existing promotion opportunity, never
    /// supply credit to the measured counter or a future owner.
    pub(crate) fn initial_demand(&self, estimate: u64) -> bool {
        estimate >= self.cold_work
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn unseen_backedge(&self, pc: u64) -> bool {
        pc.checked_sub(self.base).and_then(|n| u32::try_from(n).ok())
            .is_some_and(|offset| self.index.get(offset).is_none())
    }

    pub fn branch(&mut self, pc: u64, target: u64, taken: bool, retired: u64) -> bool {
        self.active.transfer(
            &mut self.profiles,
            if taken { target } else { pc.saturating_add(1) },
        );
        if target > pc {
            return false;
        }
        let Some(offset) = pc
            .checked_sub(self.base)
            .and_then(|n| u32::try_from(n).ok())
        else {
            return false;
        };
        let id = if let Some(id) = self.index.get(offset) {
            id
        } else {
            if !taken {
                return false;
            }
            let id = self.profiles.len() as u32;
            if !self.index.set(offset, id) {
                return false;
            }
            self.profiles.push(Profile {
                header: target,
                backedge: pc,
                total: 0,
                entries: 0,
                streak: 0,
                last_retired: retired,
                active: None,
                requested: false,
            });
            id
        };
        if !taken {
            self.active.deactivate(&mut self.profiles, id);
            return false;
        }
        let p = &mut self.profiles[id as usize];
        if p.active.is_none() {
            p.entries = p.entries.saturating_add(1);
            p.last_retired = retired;
            p.streak = 0;
            self.active.activate(&mut self.profiles, id);
            return false;
        }
        let work = retired.saturating_sub(p.last_retired);
        p.last_retired = retired;
        p.total = p.total.saturating_add(work);
        p.streak = p.streak.saturating_add(work);
        let sustained = p.total / p.entries.max(1) > 32 || p.streak >= 4 * self.min_streak;
        if !p.requested && p.total >= self.cold_work && p.streak >= self.min_streak && sustained {
            p.requested = true;
            true
        } else {
            false
        }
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
