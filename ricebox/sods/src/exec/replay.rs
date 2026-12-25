//! When a repeated run may pay for new translations.
//!
//! Every request of a batch restarts from one checkpoint and repeats most
//! of the request before it. A start that is used a little in each request
//! earns its translation after enough of them, but one new region per
//! request never lets the host finish optimizing the others. So evidence
//! from earlier requests waits for requests 1, 2, 4, 8 and so on. Waiting
//! at most doubles what the start had cost when it became due, and only
//! logarithmically many requests review: `Execution.review_wait` and
//! `Execution.review_count` in the proof. Evidence from one request alone
//! never waits.

#[derive(Default)]
pub(crate) struct Replays {
    /// The running request since its checkpoint, from 1. 0 without one.
    number: u32,
    start: u64,
    longest: u64,
    past: u64,
}

impl Replays {
    /// `units` is the work counter at the checkpoint.
    pub(crate) fn checkpoint(&mut self, units: u64) {
        *self = Self { number: 1, start: units, longest: 0, past: self.past };
    }

    /// The counter returns from `units` to the checkpoint.
    pub(crate) fn restart(&mut self, units: u64) {
        let run = units - self.start;
        self.longest = self.longest.max(run);
        self.past += run;
        self.number = self.number.saturating_add(1);
    }

    pub(crate) fn number(&self) -> u32 { self.number }

    /// Is this one of the requests that use what earlier ones observed? A
    /// run far beyond every earlier one is new work, not a repetition.
    pub(crate) fn reviews(&self, units: u64) -> bool {
        self.number & self.number.wrapping_sub(1) == 0 || (units - self.start) / 2 > self.longest
    }

    /// How often a start must have become due to be translated now. A review
    /// takes what became due once in 16 requests, or 16 times in all. That
    /// it is due in this very request is chance: judged by that, every
    /// review would find other starts. `Execution.copy_quiet` in the proof
    /// says what a saved copy gains from it.
    pub(crate) fn price(&self, units: u64) -> Option<u8> {
        if (units - self.start) / 2 > self.longest { return Some(1); }
        self.reviews(units).then(|| (self.number / 16).clamp(1, 16) as u8)
    }

    /// All work done, including what was rolled back.
    pub(crate) fn total(&self, units: u64) -> u64 { self.past + units }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_runs_review_at_powers_of_two_or_beyond_the_longest() {
        let mut r = Replays::default();
        assert!(r.reviews(u64::MAX) && r.total(7) == 7);
        r.checkpoint(100);
        let reviewed: Vec<u32> = (1..=40).filter(|_| {
            let now = r.reviews(110);
            r.restart(110);
            now
        }).collect();
        assert_eq!(reviewed, [1, 2, 4, 8, 16, 32]);
        assert_eq!(r.total(100), 500);
        assert!(!r.reviews(121) && r.reviews(122));
        r.checkpoint(110);
        assert!(r.reviews(110) && r.number() == 1);
        let prices: Vec<_> = (1..=128).filter_map(|_| {
            let price = r.price(120);
            r.restart(120);
            price
        }).collect();
        assert_eq!(prices, [1, 1, 1, 1, 1, 2, 4, 8]);
        assert!(r.price(130).is_none() && r.price(132) == Some(1));
    }
}
