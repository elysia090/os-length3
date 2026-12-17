//! Certify two reconverging paid arms by their shared transfer, not by an
//! instruction spelling. One arm skips a forward interval of the witnessed
//! trace. Unproved joins remain ordinary observed departures.

use super::{ARITHMETIC, Cpu, CutRefusal, EntryDecode, Form, ObservedForm, Observer,
    ONE, PrefixPlan, RegisterEffect, Relation, Step, Symbols, Window, order_clock};

pub(super) struct Weighted {
    pub(super) fork: u32,
    pub(super) join: u32,
    pub(super) join_pc: u64,
    pub(super) delta: [u64; 16],
    choice: Relation,
}

impl Weighted {
    pub(super) fn verify(
        trace: &[EntryDecode], steps: &[Step], claims: &[(u32, ObservedForm)], long: &[Form; 16],
    ) -> Option<Self> {
        let [(fork, choice @ ObservedForm::Order(test, operands)), (tail, terminal)] = claims else {
            return None;
        };
        if *tail as usize + 1 != steps.len() { return None; }
        let choose = &steps[*fork as usize];
        let RegisterEffect::Branch { displacement, .. } = choose.effect else { return None; };
        if choose.next != choose.continuing { return None; }
        let join_pc = Cpu::branch_destination(choose.next, displacement);
        let join = trace.binary_search_by_key(&join_pc, EntryDecode::pc).ok()?;
        if join <= *fork as usize + 1 { return None; }

        // The prefix is common; the short arm resumes at the witnessed
        // join. All data and flag transfers are interpreted by Symbols.
        let mut short = Symbols::new(true);
        for (i, step) in steps.iter().enumerate() {
            if i <= *fork as usize || i >= join { short.apply(step.effect)?; }
        }
        if short.killed_flags != ARITHMETIC { return None; }
        let latch = steps.last()?;
        let RegisterEffect::Branch { cc, displacement } = latch.effect else { return None; };
        let taken = Cpu::branch_destination(latch.next, displacement) == latch.continuing;
        // It is the same terminal observation on either arm, including the
        // real producing operands. No second hidden latch is allowed.
        if &short.departure(cc, taken)? != terminal { return None; }

        let mut delta = [0u64; 16];
        for ((out, shorter), longer) in delta.iter_mut().zip(&short.forms).zip(long) {
            let mut difference = shorter.clone();
            difference.update(longer, true);
            *out = difference.constant()?;
        }
        let shift = std::array::from_fn(|i| {
            let mut f = Form::variable(i);
            f.add(ONE, delta[i]);
            f
        });
        if !choice.unchanged_by(&shift) || !terminal.unchanged_by(&shift) { return None; }
        // One translation commutation implies it for every nonnegative
        // multiple. The actual orbit is T^n(s) + H(n) * delta.
        for (form, d) in long.iter().zip(delta) {
            let mut expected = form.clone();
            expected.add(ONE, d);
            if form.after(&shift)? != expected { return None; }
        }
        let choice = Relation::verify(*test, [operands[0].clone(), operands[1].clone()], long)?;
        Some(Self { fork: *fork, join: join as u32, join_pc, delta, choice })
    }

    pub(super) fn prefix(
        &self, latch: &Observer, state: &[u64; 16], long: u32, budget: u32,
    ) -> Result<PrefixPlan, CutRefusal> {
        let long = u64::from(long);
        let gap = u64::from(self.join - self.fork - 1);
        let funded = u64::from(budget);
        let upper = funded / (long - gap);
        // In particular, don't evaluate any slopes for an unpaid lap.
        if upper == 0 {
            return Ok(PrefixPlan { paid: budget, skipped_paid: 0, skipped_laps: 0,
                skipped_short_laps: 0, leaves: false });
        }
        let mut evaluate = |form: &Form| form.value(state);
        let counts = Counts::for_entry(&self.choice, upper, &mut evaluate);
        let paid = |n| long*n - gap*counts.short(n);
        let complete = last_funded(funded / long, upper, funded, paid);
        let terminal = if complete == 0 { None } else {
            let window = Window { lo: 0, hi: complete-1 };
            window.checked_rank(latch.first(window, &mut evaluate))?
        };
        let keep = terminal.map_or(complete, |n| n+1);
        let skipped_laps = keep.saturating_sub(1);
        let skipped_short_laps = counts.short(skipped_laps);
        let skipped_paid = u32::try_from(long*skipped_laps - gap*skipped_short_laps)
            .map_err(|_| CutRefusal::Meaning)?;
        let paid = if terminal.is_some() { u32::try_from(paid(keep)).map_err(|_| CutRefusal::Meaning)? }
            else { budget };
        if skipped_paid > paid || paid > budget { return Err(CutRefusal::Meaning); }
        Ok(PrefixPlan { paid, skipped_paid, skipped_laps, skipped_short_laps, leaves: terminal.is_some() })
    }
}

/// C(n) is strictly increasing: each complete lap pays either L or L-gap.
fn last_funded(mut lo: u64, mut hi: u64, budget: u64, paid: impl Fn(u64) -> u64) -> u64 {
    while lo < hi {
        let probe = lo + (hi-lo).div_ceil(2);
        if paid(probe) <= budget { lo = probe; }
        else { hi = probe-1; }
    }
    lo
}

struct Counts {
    origin: u64,
    first: u64,
    lhs: [u64; 2],
    rhs: [u64; 2],
    want_less: bool,
}
impl Counts {
    fn for_entry(relation: &Relation, bound: u64, evaluate: &mut impl FnMut(&Form) -> u64) -> Self {
        let origin = relation.lhs.series.origin.max(relation.rhs.series.origin);
        let first = u64::from(origin != 0
            && relation.test.order(evaluate(&relation.lhs.initial), evaluate(&relation.rhs.initial)));
        let (lhs, rhs) = if bound > origin {
            let mut word = |row: &super::ObservationRow| {
                let initial = row.series.coefficient(0, origin, evaluate);
                let slope = if bound > origin+1 { row.series.coefficient(1, origin, evaluate) } else { 0 };
                [initial, slope]
            };
            relation.test.words(word(&relation.lhs), word(&relation.rhs))
        } else { ([0;2], [0;2]) };
        Self { origin, first, lhs, rhs, want_less: relation.test.want_less }
    }

    fn short(&self, n: u64) -> u64 {
        if n == 0 { return 0; }
        self.first + order_clock::count(self.lhs, self.rhs, n.saturating_sub(self.origin), self.want_less)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_agrees_with_each_explicitly_paid_prefix() {
        for long in 2..=9u64 {
            for gap in 1..long {
                for mask in 0..=31u64 {
                    let paid = |n| long*n - gap*(0..n).filter(|&k| mask & (1 << (k%5)) != 0).count() as u64;
                    for budget in 0..=70 {
                        let found = last_funded(budget/long, budget/(long-gap), budget, paid);
                        assert_eq!(found, (0..=budget).take_while(|&n| paid(n)<=budget).last().unwrap());
                    }
                }
            }
        }
    }
}
