//! A proved closed lap survives a short first visit. This cache holds plans
//! for scheduling only: a taken edge and current dependencies still gate
//! preparation, and the ordinary bind validates the owner independently.
use super::{HotLoops, LoopReturn};
use crate::{compiler::region::Plan, execution::runtime::Engine, compiler::wasm::CountdownDemand};

pub(crate) enum ReachedLap {
    Discover,
    Offer(Plan),
    NoOffer,
}

struct Candidate {
    profile: usize,
    plan: Plan,
    countdown: CountdownDemand,
    paid: u64,
}

#[derive(Default)]
pub(super) struct PendingLaps {
    records: Vec<Candidate>,
    starts: usize,
    victim: usize,
}

impl PendingLaps {
    pub(super) fn charge_return(&mut self, slot: usize, retired: u64) -> u64 {
        let c = &mut self.records[slot];
        // A consecutive, complete return matches exactly one proved lap.
        // No credit for unrelated work, the exiting lap, or a forecast.
        if retired == c.countdown.lap_work {
            c.paid = c.paid.saturating_add(retired);
        }
        c.paid
    }
}

impl HotLoops {
    pub(crate) fn reached_lap(&mut self, returned: &LoopReturn, registers: &[u64; 16]) -> ReachedLap {
        let p = &mut self.profiles[returned.profile];
        let Some(slot) = p.deferred else {
            return if returned.first || returned.entered && std::mem::take(&mut p.reconsider) {
                ReachedLap::Discover
            } else {
                ReachedLap::NoOffer
            };
        };
        let c = &self.reached.records[slot];
        if c.paid >= self.cold_work
            || returned.entered && c.countdown.work(registers) >= self.cold_work
        {
            ReachedLap::Offer(self.remove_lap(slot).plan)
        } else {
            ReachedLap::NoOffer
        }
    }

    #[cold]
    pub(crate) fn defer_lap(&mut self, returned: &LoopReturn, plan: Plan, countdown: CountdownDemand) {
        let starts = plan.dependencies.len();
        if starts > Engine::SPAN_CAPACITY {
            return;
        }
        // Account for complete plans, not observations or compiled versions.
        // Recovery provisions no new dependency slots and emits no code.
        while self.reached.starts + starts > Engine::SPAN_CAPACITY {
            let victim = self.reached.victim % self.reached.records.len();
            let removed = self.remove_lap(victim);
            self.profiles[removed.profile].reconsider = true;
            self.reached.victim = victim + 1;
        }
        self.reached.starts += starts;
        let slot = self.reached.records.len();
        self.reached.records.push(Candidate { profile: returned.profile, plan, countdown, paid: 0 });
        self.profiles[returned.profile].deferred = Some(slot);
    }

    fn remove_lap(&mut self, slot: usize) -> Candidate {
        let removed = self.reached.records.swap_remove(slot);
        self.reached.starts -= removed.plan.dependencies.len();
        self.profiles[removed.profile].deferred = None;
        if let Some(moved) = self.reached.records.get(slot) {
            self.profiles[moved.profile].deferred = Some(slot);
        }
        removed
    }
}
