//! Promotion is a scheduling policy, not a timing lower bound. Many short
//! invocations do not imply a profitable run. Only active loops need resetting.
use crate::cache::RelImage;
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
    active: Vec<u32>,
    cold_work: u64,
    min_streak: u64,
}
impl HotLoops {
    pub fn new(base: u64, length: u32) -> Self {
        Self {
            base,
            index: RelImage::new(length),
            profiles: Vec::new(),
            active: Vec::new(),
            cold_work: 4096,
            min_streak: 128,
        }
    }
    pub fn branch(&mut self, pc: u64, target: u64, taken: bool, retired: u64) -> bool {
        self.transfer(if taken { target } else { pc.saturating_add(1) });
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
            self.deactivate(id);
            return false;
        }
        let p = &mut self.profiles[id as usize];
        if p.active.is_none() {
            p.entries = p.entries.saturating_add(1);
            p.active = Some(self.active.len());
            self.active.push(id);
            p.last_retired = retired;
            p.streak = 0;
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
    fn transfer(&mut self, destination: u64) {
        let mut i = 0;
        while i < self.active.len() {
            let id = self.active[i];
            let p = &self.profiles[id as usize];
            if destination < p.header || destination > p.backedge {
                self.deactivate(id);
            } else {
                i += 1;
            }
        }
    }
    fn deactivate(&mut self, id: u32) {
        let p = &mut self.profiles[id as usize];
        p.streak = 0;
        if let Some(position) = p.active.take() {
            self.active.swap_remove(position);
            if let Some(&moved) = self.active.get(position) {
                self.profiles[moved as usize].active = Some(position);
            }
        }
    }
    pub fn leave(&mut self) {
        while let Some(&id) = self.active.last() {
            self.deactivate(id);
        }
    }
}
