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
//!
//! The requests are counted from the last change of work. A request that no
//! review serves and that still needs many translations runs code none
//! before it ran. Counted from the first request of the machine, such work
//! would find its reviews far apart and stay half translated.

use super::profile::COLD_WORK;

#[derive(Default)]
pub(crate) struct Replays {
    /// The running request since its checkpoint, from 1. 0 without one.
    number: u32,
    /// The request after which the work changed last.
    since: u32,
    start: u64,
    longest: u64,
    past: u64,
    /// Is this the original of copies?
    copies: bool,
}

/// A start visited this often by repeated requests repays its translation.
/// Less than the visits of one request that does, as those may be its last.
pub(crate) const EARNED: u16 = COLD_WORK as u16 / 8;
/// Copies of the machine will repeat its requests for long, so far fewer
/// visits repay a translation. Of 2, 8 and 32, 8 made the fastest copies of
/// Python. It slows the first requests of a machine that is not copied.
/// `Execution.copy_quiet` in the proof says what a saved copy gains.
const EARNED_FOR_COPIES: u16 = 8;
/// So many translations in one request without a review are new work.
const CHANGED: u64 = 32;

impl Replays {
    /// `units` is the work counter at the checkpoint.
    pub(crate) fn checkpoint(&mut self, units: u64) {
        *self = Self { number: 1, since: 0, start: units, longest: 0, past: self.past, copies: self.copies };
    }

    /// The counter returns from `units` to the checkpoint, after a request
    /// that asked for `fresh` translations.
    pub(crate) fn restart(&mut self, units: u64, fresh: u64) {
        let run = units - self.start;
        if fresh >= CHANGED && !self.reviews(self.start) { self.since = self.number; }
        self.longest = self.longest.max(run);
        self.past += run;
        self.number = self.number.saturating_add(1);
    }

    pub(crate) fn number(&self) -> u32 { self.number }

    /// The running request since the last change of work, from 1.
    fn turn(&self) -> u32 { self.number - self.since }

    /// Is this one of the requests that use what earlier ones observed? A
    /// run far beyond every earlier one is new work, not a repetition.
    pub(crate) fn reviews(&self, units: u64) -> bool {
        self.turn() & self.turn().wrapping_sub(1) == 0 || (units - self.start) / 2 > self.longest
    }

    pub(crate) fn expect_copies(&mut self) { self.copies = true; }

    /// The visits that repay a translation at a review in the running request.
    pub(crate) fn earned(&self) -> u16 { if self.copies { EARNED_FOR_COPIES } else { EARNED } }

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
            r.restart(110, 0);
            now
        }).collect();
        assert_eq!(reviewed, [1, 2, 4, 8, 16, 32]);
        assert_eq!(r.total(100), 500);
        assert!(!r.reviews(121) && r.reviews(122));
        r.checkpoint(110);
        assert!(r.reviews(110) && r.number() == 1);
        assert_eq!(r.earned(), EARNED);
        for _ in 1..=128 { r.restart(120, 0); }
        assert_eq!((r.number(), r.reviews(110)), (129, false));
        assert_eq!(r.earned(), EARNED);
        r.expect_copies();
        r.checkpoint(110);
        assert_eq!(r.earned(), EARNED_FOR_COPIES);
        for _ in 1..=128 { r.restart(120, 0); }
        // New work starts its own count. Neither what a review translates
        // nor a few late starts do.
        r.restart(120, CHANGED - 1);
        assert!(!r.reviews(110));
        r.restart(120, CHANGED);
        let reviewed: Vec<_> = (1..=20).filter(|_| {
            let now = r.reviews(110);
            r.restart(120, if now { CHANGED } else { 0 });
            now
        }).collect();
        assert_eq!((reviewed, r.number()), (vec![1, 2, 4, 8, 16], 151));
        assert!(!r.reviews(130) && r.reviews(132));
    }
}
