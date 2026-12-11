//! One idempotent pending latch in a deterministic retirement clock. There
//! is no queue of elapsed periods, observable device side effect, or host clock.
use std::num::NonZeroU64;

pub(super) struct Periodic {
    next: Option<u64>,
    period: NonZeroU64,
    pending: bool,
    #[cfg(feature = "protected-irq-boundary-meter")]
    plans: u64,
    #[cfg(feature = "protected-irq-boundary-meter")]
    visits: u64,
    #[cfg(feature = "protected-irq-boundary-meter")]
    folds: u64,
    #[cfg(feature = "protected-irq-boundary-meter")]
    checks: u64,
}

impl Periodic {
    pub(super) fn new(first: u64, period: NonZeroU64) -> Self {
        Self {
            next: Some(first),
            period,
            pending: false,
            #[cfg(feature = "protected-irq-boundary-meter")]
            plans: 0,
            #[cfg(feature = "protected-irq-boundary-meter")]
            visits: 0,
            #[cfg(feature = "protected-irq-boundary-meter")]
            folds: 0,
            #[cfg(feature = "protected-irq-boundary-meter")]
            checks: 0,
        }
    }

    /// A batch can have crossed arbitrarily many unobservable expiries. The
    /// first later endpoint is now + (period - ((now - next) mod period)).
    /// This avoids ever representing the number of expired periods.
    pub(super) fn advance(&mut self, now: u64) {
        #[cfg(feature = "protected-irq-boundary-meter")]
        {
            self.checks = self.checks.saturating_add(1);
        }
        if let Some(next) = self.next
            && next <= now
        {
            let period = self.period.get();
            let distance = period - (now - next) % period;
            self.next = now.checked_add(distance);
            self.pending = true;
            #[cfg(feature = "protected-irq-boundary-meter")]
            {
                self.folds = self.folds.saturating_add(1);
            }
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.pending
    }
    pub(super) fn phase(&self) -> u64 {
        if self.pending {
            2
        } else {
            u64::from(self.next.is_some())
        }
    }
    pub(super) fn consume(&mut self) {
        self.pending = false;
    }
    pub(super) fn removable(&self, now: u64) -> bool {
        !self.pending && self.next.is_none_or(|next| next > now)
    }

    /// One fixed-list query for an ordinary straight-line prefix, not per
    /// instruction. A live input grant rules out a new timer or observation
    /// in the body; real control/unsupported actions cut it precisely.
    // Stable Rust uses the same selection rule in both profiles; the
    // metered profile alone records query/visit counts.
    pub(super) fn prefix(&mut self, left: u32, now: u64, enabled: bool, shadow: bool) -> u32 {
        #[cfg(feature = "protected-irq-boundary-meter")]
        {
            self.plans = self.plans.saturating_add(1);
        }
        let event = if shadow {
            Some(1) // next actually retired instruction can clear inhibition
        } else if enabled {
            // Any currently due, open event was already offered by the caller.
            self.next.map(|next| next.saturating_sub(now))
        } else {
            None // idempotent latch; no observer can see concealed expiries
        };
        let mut cut = u64::MAX;
        for distance in [Some(u64::from(left)), Some(u64::MAX - now), event] {
            #[cfg(feature = "protected-irq-boundary-meter")]
            {
                self.visits = self.visits.saturating_add(1);
            }
            if let Some(n) = distance {
                cut = cut.min(n);
            }
        }
        // The first list item bounds the result to u32 even if clocks are wide.
        cut as u32
    }

    pub(super) fn value(&self, field: u32) -> u64 {
        match field {
            #[cfg(feature = "protected-irq-boundary-meter")]
            6 => self.plans,
            #[cfg(feature = "protected-irq-boundary-meter")]
            7 => self.visits,
            #[cfg(feature = "protected-irq-boundary-meter")]
            8 => self.folds,
            9 => u64::from(self.next.is_some()),
            10 => self.next.unwrap_or(0),
            #[cfg(feature = "protected-irq-boundary-meter")]
            11 => self.checks,
            _ => 0,
        }
    }
}
