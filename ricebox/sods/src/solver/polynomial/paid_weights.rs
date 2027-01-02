//! The cost of n laps is length*n minus the work omitted at proved joins.
//! Without a join the saving is zero. Admission and restoration are shared.
use super::{
    Alu, Cpu, Form, ONE, ObservedForm, Op, Operand, Step, Symbols, Width,
    independent::Bits,
    orbit::{Guard, Orbit},
    order_clock,
};

// The low mask divides every operand modulus allowed by Symbols::project.
// All additions before the last AND therefore collapse into one bias.
// After it, only the last 32-bit truncation and the final 64-bit sum matter.
#[derive(Clone, Copy)]
struct Sum {
    reduced: u64,
    mask: u64,
    narrow: Option<u32>,
    add: u64,
}

impl Sum {
    const INPUT: Self = Self { reduced: 0, mask: u64::MAX, narrow: None, add: 0 };

    fn append(&mut self, op: Alu, width: Width, value: u64, count: u32) {
        if op == Alu::And {
            self.reduced = self.reduced.wrapping_add(u64::from(self.narrow.unwrap_or(0))).wrapping_add(self.add);
            self.mask = value & width.mask();
            self.narrow = None;
            self.add = 0;
        } else {
            let delta = value.wrapping_mul(u64::from(count));
            self.add = match op {
                Alu::Add | Alu::Inc => self.add.wrapping_add(delta),
                Alu::Sub | Alu::Dec => self.add.wrapping_sub(delta),
                _ => unreachable!(),
            };
            if width == Width::Dword {
                self.narrow = Some(self.narrow.unwrap_or(0).wrapping_add(self.add as u32));
                self.add = 0;
            }
        }
    }

    fn value(self, x: u64) -> u64 {
        let word = x.wrapping_add(self.reduced) & self.mask;
        let base = self.narrow.map_or(word, |n| u64::from((word as u32).wrapping_add(n)));
        base.wrapping_add(self.add)
    }
}

enum Word {
    Linear(Box<super::independent::Gf2>),
    Replay(std::rc::Rc<Vec<Op>>),
    Polynomial(u64, Form),
    Projected(Sum),
    Isolated(Bits),
}

// A prefix is determined by the last write of each register and
// each class of flags. Store one formula per actual destination, in
// ordinal order. No register file per cut and no expansion of runs.
#[derive(Default)]
pub(super) struct Outputs {
    words: [Vec<(u32, Word)>; 16],
    flags: [Vec<usize>; 3],
    // The prefix map of a GF(2) group, advanced step by step.
    pub(super) group: Option<super::independent::Gf2>,
    // The steps of an eventually periodic group, replayed for a prefix.
    pub(super) cyclic: Option<(u16, Vec<Op>)>,
    replayed: usize,
}

impl Outputs {
    pub(super) fn record(&mut self, i: usize, step: &Step, symbols: &Symbols, state: &[u64; 16]) {
        use crate::arch::x86::{CF, OF, ZF};
        use crate::ir::Op::*;
        let mask = step.effect.written_arithmetic_flags();
        // A product changes CF/OF. INC/DEC leave CF. All remaining
        // status bits have the same producer as ZF in this vocabulary.
        for (writers, bit) in self.flags.iter_mut().zip([CF, OF, ZF]) {
            if mask & bit != 0 { writers.push(i); }
        }
        if let Some(g) = &mut self.group && step.effect.registers() & g.members.iter().fold(0u16, |m, &r| m | 1 << r) != 0 {
            g.step(step.effect);
            if let Move(_, r, _) | Shift(_, _, r, _) | Arithmetic(_, _, r, _) = step.effect {
                self.words[r.index as usize].push((step.ordinal, Word::Linear(Box::new(g.clone()))));
            }
            return;
        }
        if let Some((members, steps)) = &self.cyclic && step.effect.registers() & members != 0 {
            self.replayed += 1;
            let prefix = std::rc::Rc::new(steps[..self.replayed].to_vec());
            if let Address(_, r, _) | Move(_, r, _) | Product(_, r, ..) | Shift(_, _, r, _) | Arithmetic(_, _, r, _) = step.effect {
                self.words[r.index as usize].push((step.ordinal, Word::Replay(prefix)));
            }
            return;
        }
        let (w, r) = match step.effect {
            Address(w,r,_) | Move(w,r,_) | Product(w,r,..) | Shift(_,w,r,_) => (w, r),
            Arithmetic(op,w,r,_) if super::writes_destination(op) => (w, r),
            Exchange(w, a, b) => {
                for r in [a, b] {
                    let j = r.index as usize;
                    self.words[j].push((step.ordinal, Word::Polynomial(w.mask(), symbols.forms[j].clone())));
                }
                return;
            }
            _ => return,
        };
        let j = r.index as usize;
        let prior = self.words[j].last().map(|(_, word)| word);
        let word = match step.effect {
            // The only carry writer is itself a selected flag producer.
            // It publishes its isolated destination once, in ordinal order.
            Arithmetic(Alu::Adc | Alu::Sbb, ..) => return,
            Arithmetic(op, _, _, src) if symbols.projected & (1 << j) != 0 => {
                let mut sum = match prior { Some(Word::Projected(s)) => *s, _ => Sum::INPUT };
                let value = match src {
                    Operand::Immediate(x) => x,
                    Operand::Register(r) => state[r.index as usize],
                    Operand::Memory(_) => unreachable!("the solver has no loads"),
                };
                sum.append(op, w, value, step.count);
                Word::Projected(sum)
            }
            Arithmetic(op @ (Alu::And | Alu::Or | Alu::Xor), _, _, Operand::Immediate(x)) => {
                let mut map = match prior { Some(Word::Isolated(m)) => *m, _ => Bits::identity(w) };
                map.append(op, w, x, step.count);
                Word::Isolated(map)
            }
            _ => Word::Polynomial(w.mask(), symbols.forms[j].clone()),
        };
        self.words[j].push((step.ordinal, word));
    }

    fn before(&self, cpu: &mut Cpu, input: &[u64; 16], words: &[u64; 16], at: u32) {
        for (i, writes) in self.words.iter().enumerate() {
            let end = writes.partition_point(|&(pos, ..)| pos < at);
            // Calls advance monotonically. An unrecorded word retains its
            // input or the result of the unique carry writer just restored.
            if let Some((_, word)) = writes[..end].last() {
                cpu.registers[i] = match word {
                    Word::Polynomial(mask, form) => form.value(words) & mask,
                    Word::Projected(sum) => sum.value(input[i]),
                    Word::Isolated(map) => map.apply(input[i], 1),
                    Word::Linear(g) => g.value(i, input),
                    Word::Replay(steps) => {
                        let mut cpu = Cpu::default();
                        cpu.registers = *input;
                        for &e in steps.iter() { e.apply(&mut cpu, 0); }
                        cpu.registers[i]
                    }
                };
            }
        }
    }

    // Only the last writer of each flag and the selected operation
    // need actual x86 arithmetic. The final run can itself be split.
    // `words` are the registers before their reduction to 32 bits, and
    // after a complete lap those of the next.
    pub(super) fn finish(&self, steps: &[Step], cpu: &mut Cpu, words: &mut [u64; 16], end: u32) -> u64 {
        let (input, start) = (cpu.registers, *words);
        let last = steps.partition_point(|s| s.ordinal < end) - 1;
        let mut order = self.flags.each_ref().map(|v| {
            let n = v.partition_point(|&i| i < last);
            v[..n].last().copied()
        });
        order.sort_unstable();
        let mut prior = None;
        for i in order.into_iter().flatten() {
            if prior == Some(i) { continue; }
            prior = Some(i);
            let s = &steps[i];
            self.before(cpu, &input, &start, s.ordinal);
            s.effect.apply_run(cpu, s.end(), s.count);
        }
        let step = &steps[last];
        self.before(cpu, &input, &start, step.ordinal);
        let n = end - step.ordinal;
        debug_assert!(n > 0 && n <= step.count);
        let next = step.pc + u64::from(n) * u64::from(step.length);
        cpu.pc = step.effect.apply_run(cpu, next, n).unwrap_or(next);
        for (i, writes) in self.words.iter().enumerate() {
            words[i] = match writes[..writes.partition_point(|w| w.0 < end)].last() {
                Some((_, Word::Polynomial(_, form))) => form.value(&start),
                Some(_) => cpu.registers[i],
                None if cpu.registers[i] == input[i] => start[i],
                None => cpu.registers[i],
            };
        }
        next - u64::from(step.length)
    }
}

pub(super) struct Discount {
    pub(super) outputs: Box<Outputs>,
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
        let Op::Branch { displacement, .. } = choose.effect else {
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
        let mut outputs = Box::<Outputs>::default();
        for (i, step) in steps.iter().enumerate() {
            if step.ordinal <= *fork || step.ordinal >= join {
                short.apply(step, &mut assumptions)?;
                outputs.record(i, step, &short, state);
            }
        }
        let Op::Branch { cc: Some(cc), .. } = latch.effect else {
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
        Some(Self { outputs, fork: *fork, join, join_pc, delta, choice: orbit.guards.remove(slot) })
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
        // Include the next choice only when the prefix can pass its fork.
        let min = length - gap;
        let counts = arm.map_or_else(Counts::default, |a| {
            let bound = u64::from(budget / min) + u64::from(budget % min > a.fork);
            a.choice.counts(orbit, x, bound)
        });
        Self { length: length.into(), gap: gap.into(), counts }
    }

    // Same affine words as the aggregate price, evaluated at a single
    // rank. This avoids subtracting two floor sums for a partial arm.
    pub(super) fn takes_join(&self, rank: u64) -> bool {
        let c = &self.counts;
        if rank == 0 { return c.first; }
        let word = |[a, b]: [u64; 2]| a.wrapping_add((rank - 1).wrapping_mul(b));
        (word(c.lhs) < word(c.rhs)) == c.want_less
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
