//! The cost of n laps is length*n minus the work omitted at proved joins.
//! Without a join the saving is zero. Admission and restoration are shared.
use super::{
    Cpu, Form, ONE, ObservedForm, RegisterEffect, Step, Symbols,
    orbit::{Guard, Orbit},
    order_clock,
};

pub(super) struct Discount {
    pub(super) fork: u32,
    pub(super) join: u32,
    pub(super) join_pc: u64,
    pub(super) delta: [u64; 16],
    choice: Guard,
}

impl Discount {
    pub(super) fn verify(
        steps: &[Step],
        claims: &[(u32, ObservedForm)],
        long: &Symbols,
        orbit: &mut Orbit,
        state: &[u64; 16],
    ) -> Option<Self> {
        let [(fork, choice), (tail, terminal)] = claims else {
            return None;
        };
        let latch = steps.last()?;
        if *tail != latch.ordinal || long.narrow != 0 {
            return None;
        }
        let choose = &steps[steps.binary_search_by_key(fork, |s| s.ordinal).ok()?];
        let RegisterEffect::Branch { displacement, .. } = choose.effect else {
            return None;
        };
        let join_pc = Cpu::branch_destination(choose.end(), displacement);
        let join = steps[steps.binary_search_by_key(&join_pc, |s| s.pc).ok()?].ordinal;
        if join <= *fork + 1 {
            return None;
        }
        let slot = orbit.guards.iter().position(|g| g.position == *fork)?;
        if !orbit.guards[slot].counted(orbit) {
            return None;
        }

        let mut short = Symbols::new(steps, state);
        let mut assumptions = Vec::new();
        for step in steps {
            if step.ordinal <= *fork || step.ordinal >= join {
                short.apply(step, &mut assumptions)?;
            }
        }
        let RegisterEffect::Branch { cc: Some(cc), .. } = latch.effect else {
            return None;
        };
        if !assumptions.is_empty()
            || short.narrow != long.narrow
            || short.killed_flags != long.killed_flags
            || &short.departure(cc, true)? != terminal
        {
            return None;
        }

        short.restore_constants();
        let mut delta = [0u64; 16];
        for ((out, shorter), longer) in delta.iter_mut().zip(&short.forms).zip(&long.forms) {
            let mut difference = shorter.clone();
            difference.update(longer, true);
            *out = difference.constant()?;
        }
        let shift = std::array::from_fn(|i| {
            let mut f = Form::variable(i);
            f.add(ONE, delta[i]);
            f
        });
        if !choice.unchanged_by(&shift) || !terminal.unchanged_by(&shift) {
            return None;
        }
        for (form, d) in long.forms.iter().zip(delta) {
            let mut expected = form.clone();
            expected.add(ONE, d);
            if form.after(&shift)? != expected {
                return None;
            }
        }
        Some(Self { fork: *fork, join, join_pc, delta, choice: orbit.guards.remove(slot) })
    }
}

#[derive(Default)]
pub(super) struct Counts {
    pub(super) first: bool,
    pub(super) lhs: [u64; 2],
    pub(super) rhs: [u64; 2],
    pub(super) want_less: bool,
}

pub(super) struct Price {
    length: u64,
    gap: u64,
    counts: Counts,
}

impl Price {
    pub(super) fn new(length: u32, budget: u32, arm: Option<&Discount>, orbit: &Orbit, x: &[u64]) -> Self {
        let gap = arm.map_or(0, |a| a.join - a.fork - 1);
        let bound = budget / (length - gap);
        let counts = arm.map_or_else(Counts::default, |a| a.choice.counts(orbit, x, bound.into()));
        Self { length: length.into(), gap: gap.into(), counts }
    }

    pub(super) fn short(&self, n: u64) -> u64 {
        if self.gap == 0 || n == 0 {
            return 0;
        }
        let c = &self.counts;
        u64::from(c.first) + order_clock::count(c.lhs, c.rhs, n - 1, c.want_less)
    }

    pub(super) fn paid(&self, n: u64) -> u64 {
        self.length * n - self.gap * self.short(n)
    }

    pub(super) fn complete(&self, budget: u32) -> u64 {
        let b = u64::from(budget);
        last_funded(b / self.length, b / (self.length - self.gap), b, |n| self.paid(n))
    }
}
/// C(n) is strictly increasing: each complete lap pays either L or L-gap.
fn last_funded(mut lo: u64, mut hi: u64, budget: u64, paid: impl Fn(u64) -> u64) -> u64 {
    while lo < hi {
        let probe = lo + (hi - lo).div_ceil(2);
        if paid(probe) <= budget {
            lo = probe;
        } else {
            hi = probe - 1;
        }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_agrees_with_each_explicitly_paid_prefix() {
        for long in 2..=9u64 {
            for gap in 1..long {
                for mask in 0..=31u64 {
                    let paid = |n| long * n - gap * (0..n).filter(|&k| mask & (1 << (k % 5)) != 0).count() as u64;
                    for budget in 0..=70 {
                        let found = last_funded(budget / long, budget / (long - gap), budget, paid);
                        assert_eq!(found, (0..=budget).take_while(|&n| paid(n) <= budget).last().unwrap());
                    }
                }
            }
        }
    }
}
