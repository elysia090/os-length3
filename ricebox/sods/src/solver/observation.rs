//! Rank and clip observers before asking them to construct a clock.
//!
//! The window is in laps. The event is a particular funded instruction in
//! execution order; publishing it still belongs to the common checked cut.
use super::CutRefusal;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Event {
    pub lap: u64,
    pub position: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub lo: u64,
    pub hi: u64,
}

impl Window {
    /// Newton terms of the polynomial after rebasing to the first funded lap.
    /// Higher terms are zero at all funded arguments: binom(k,i)=0 for i>k.
    pub fn coefficients(self, degree: u8) -> usize {
        (self.hi - self.lo + 1).min(u64::from(degree) + 1) as usize
    }

    /// A solver queried on a specific paid window must not produce a rank
    /// outside it. Check before deriving a rank offset or debit.
    pub(super) fn checked_rank(self, found: Option<u64>) -> Result<Option<u64>, CutRefusal> {
        if found.is_some_and(|lap| !(self.lo..=self.hi).contains(&lap)) {
            return Err(CutRefusal::Meaning);
        }
        Ok(found)
    }

    fn before(mut self, position: u32, prior: Event) -> Option<Self> {
        // Equal laps are still in scope only for a strictly earlier position.
        self.hi = self.hi.min(prior.lap.checked_sub(u64::from(position >= prior.position))?);
        (self.lo <= self.hi).then_some(self)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Grant {
    pub length: u32,
    pub start: u32,
    pub budget: u64,
}

impl Grant {
    fn window(self, position: u32) -> Option<Window> {
        debug_assert!(position < self.length && self.start < self.length);
        let lo = u64::from(position < self.start);
        let hi = (u64::from(self.start) + self.budget)
            .checked_sub(u64::from(position) + 1)? / u64::from(self.length);
        (lo <= hi).then_some(Window { lo, hi })
    }

    #[cfg(test)]
    pub fn candidate(self, position: u32, first: impl FnOnce(u64, u64) -> Option<u64>) -> Option<Event> {
        let Window { lo, hi } = self.window(position)?;
        let lap = first(lo, hi)?;
        (lo <= lap && lap <= hi).then_some(Event { lap, position })
    }

    pub fn earliest<T>(
        self,
        observers: impl IntoIterator<Item = (u32, T)>,
        mut first: impl FnMut(T, Window) -> Option<u64>,
    ) -> Result<Option<Event>, CutRefusal> {
        let mut best = None;
        for (position, observer) in observers {
            let Some(mut window) = self.window(position) else { continue };
            if let Some(prior) = best {
                let Some(clipped) = window.before(position, prior) else { continue };
                window = clipped;
            }
            if let Some(lap) = window.checked_rank(first(observer, window))? {
                best = Some(Event { lap, position });
            }
        }
        Ok(best)
    }

    #[cfg(test)]
    pub fn paid(self, event: Event) -> u32 {
        let distance = event.lap * u64::from(self.length) + u64::from(event.position) + 1 - u64::from(self.start);
        debug_assert!(distance > 0 && distance <= self.budget);
        distance as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reported_rank_must_fit_its_paid_window() {
        let window = Window { lo: 1, hi: 2 };
        assert_eq!(window.checked_rank(None), Ok(None));
        assert_eq!(window.checked_rank(Some(1)), Ok(Some(1)));
        assert_eq!(window.checked_rank(Some(2)), Ok(Some(2)));
        for outside in [0, 3, u64::MAX] {
            assert_eq!(window.checked_rank(Some(outside)), Err(CutRefusal::Meaning));
        }
    }

    #[test]
    fn phases_are_clipped_before_a_clock_is_requested() {
        let grant = Grant { length: 5, start: 3, budget: 13 };
        let mut seen = Vec::new();
        let first = grant.earliest([(2, Some(2)), (4, Some(0)), (0, None), (3, Some(0))],
            |answer, window| { seen.push(window); answer });
        assert_eq!(first, Ok(Some(Event { lap: 0, position: 3 })));
        assert_eq!(seen, [Window { lo: 1, hi: 2 }, Window { lo: 0, hi: 1 }, Window { lo: 0, hi: 0 }]);
        assert_eq!(grant.earliest([(1, ())], |_, _| Some(0)), Err(CutRefusal::Meaning));
    }
}
