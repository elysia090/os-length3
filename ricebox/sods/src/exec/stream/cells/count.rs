//! An inner loop as one map of its start registers and its trip count.
//! In each lap a register keeps its word, gains the same amount as in the
//! lap before, gains a sum of such registers, or is computed anew. The
//! latch compares words whose difference moves by one, so the count is a
//! polynomial of the start registers, and so is every register after it
//! (`Execution.counted_run`). The count may change with each outer lap.
use super::whole::{Micro, evaluate};
pub(crate) use super::whole::Value;
use super::*;
use crate::arch::x86::{ARITHMETIC, decode::Alu};

/// A sum of multiples of the registers at the start of a lap.
pub(crate) type Sum = ([u64; 16], u64);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Change {
    Kept,
    // What it gains, and whether only from registers no lap writes.
    Gains(Sum, bool),
    Anew(Value),
}

pub(crate) struct Counted {
    pub(crate) length: u32,
    pub(crate) change: [Change; 16],
    // Its low doubleword only.
    pub(crate) narrow: u16,
    // The laps are one less the difference times `step`.
    pub(crate) width: Width,
    pub(crate) difference: Sum,
    pub(crate) step: u64,
    // An order test also needs its first operands in order.
    pub(crate) order: Option<(Sum, Operand, u8)>,
}

/// Registers no operand of the lap names.
pub(super) struct Spare {
    pub count: u8,
    pub scratch: u8,
    pub work: u8,
    // The count expected next and its triangular number.
    pub series: Option<(u8, u8, i64)>,
}

fn times(a: Sum, k: u64) -> Sum { (a.0.map(|t| t.wrapping_mul(k)), a.1.wrapping_mul(k)) }
fn plus(a: Sum, b: Sum) -> Sum { (std::array::from_fn(|r| a.0[r].wrapping_add(b.0[r])), a.1.wrapping_add(b.1)) }
fn at(s: Sum, registers: &[u64; 16]) -> u64 {
    s.0.iter().zip(registers).fold(s.1, |sum, (k, v)| sum.wrapping_add(k.wrapping_mul(*v)))
}
/// The same multiple with the least magnitude. The tape follows a narrow
/// word before its reduction and refuses one that leaves its width.
fn least(k: u64, w: Width) -> u64 {
    let shift = 64 - w.bits();
    ((k << shift) as i64 >> shift) as u64
}
fn holds(cc: u8, w: Width, a: u64, b: u64) -> bool {
    let shift = 64 - w.bits();
    let (a, b) = (a << shift, b << shift);
    match cc { 3 => a >= b, 6 => a <= b, 13 => a as i64 >= b as i64, _ => a as i64 <= b as i64 }
}

/// The operations of one lap of an inner loop on registers alone.
pub(super) fn body(lap: &[Visit]) -> Option<Vec<Op>> {
    lap.iter().map(|v| match v.instruction {
        _ if v.counted.is_some() => None,
        i @ (Instruction::Mov(..) | Instruction::Alu(..) | Instruction::Multiply(..) | Instruction::Branch(..)) => Op::lower(i),
        i => Op::lower(i).filter(|op| matches!(op, Op::Address(..))),
    }).collect()
}

impl Counted {
    /// The most laps, so that no sum of the work of all laps wraps.
    pub(crate) fn most(&self) -> u64 { (1 << 28) / u64::from(self.length) }

    /// The loop that `tail` closes, if its lap has no other branch.
    pub(crate) fn at(plan: &Plan, tail: usize) -> Option<Self> {
        Self::of(&body(&walk(plan, tail, 1, |_| None)?)?)
    }

    /// The loop whose one lap is `body`, closed by its last operation.
    pub(super) fn of(body: &[Op]) -> Option<Self> {
        let (&Op::Branch { cc: Some(cc), .. }, body) = body.split_last()? else { return None };
        if body.len() > 24 { return None; }
        let mut state: [Value; 16] = std::array::from_fn(Value::start);
        let (mut cpu, mut flags) = (Cpu::default(), 0);
        // The operands of the last test, or its result and zero.
        let mut test = None;
        for &op in body {
            if op.load().is_some() || matches!(op, Op::Branch { .. } | Op::Jump(_)) || op.read_flags() != 0
                || (destinations(op) | u32::from(op.registers())) & !0xffef != 0 { return None; }
            let read = |state: &[Value; 16], v: Operand, w| match v {
                Operand::Register(r) if !r.high => state[usize::from(r.index)].read(w),
                Operand::Immediate(v) => Some(([0; 16], v & w.mask())),
                _ => None,
            };
            let compared = match op {
                Op::Arithmetic(Alu::Compare, w, a, b) => Some((w, read(&state, Operand::Register(a), w)?, read(&state, b, w)?, Some(b))),
                _ => None,
            };
            evaluate(&Micro::plain(op), &mut state, &mut cpu, &mut flags)?;
            if op.written_arithmetic_flags() & crate::arch::x86::ZF == 0 { continue; }
            test = Some(match op {
                Op::Arithmetic(Alu::Compare, ..) => compared?,
                Op::Arithmetic(Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec, w, d, _) => (w, read(&state, Operand::Register(d), w)?, ([0; 16], 0), None),
                Op::Arithmetic(Alu::Test, w, d, Operand::Register(v)) if d == v => (w, read(&state, Operand::Register(d), w)?, ([0; 16], 0), None),
                _ => return None,
            });
        }
        let (width @ (Width::Dword | Width::Qword), mut a, mut b, compared) = test? else { return None };
        let mut narrow = 0u16;
        for (r, v) in state.iter().enumerate() {
            if matches!(v, Value::Sum { narrow: true, .. }) { narrow |= 1 << r; }
        }
        let kept = |r: usize| state[r] == Value::start(r);
        let fixed = |s: &Sum| (0..16).all(|r| s.0[r] == 0 || kept(r));
        let gain = |r: usize| match state[r] {
            Value::Sum { mut terms, constant, .. } if terms[r] == 1 => {
                terms[r] = 0;
                Some((terms, constant))
            }
            _ => None,
        };
        // A whole word cannot follow a register of which only the low
        // half moves evenly.
        let whole = |s: &Sum| (0..16).all(|r| s.0[r] == 0 || narrow & 1 << r == 0);
        let mut change = [Change::Kept; 16];
        for r in 0..16 {
            if kept(r) { continue; }
            let low = narrow & 1 << r != 0;
            change[r] = match gain(r) {
                Some(g) => {
                    let first = fixed(&g);
                    // What it gains may itself gain a fixed amount.
                    if !first && !(0..16).all(|z| g.0[z] == 0 || kept(z) || gain(z).is_some_and(|g| fixed(&g))) { return None; }
                    if !low && !whole(&g) { return None; }
                    Change::Gains(g, first)
                }
                None => {
                    if let Value::Sum { terms, constant, .. } = state[r] {
                        let s = (terms, constant);
                        if !low && !whole(&s) { return None; }
                        // Its last lap began one constant gain before the end.
                        if !(0..16).all(|z| terms[z] == 0 || kept(z) || gain(z).is_some_and(|g| g.0 == [0; 16])) { return None; }
                    }
                    Change::Anew(state[r])
                }
            };
        }
        let mut cc = cc;
        let mut right = compared;
        if cc != 5 && fixed(&a) {
            // The moving side first.
            (a, b) = (b, a);
            cc = match cc { 2 => 7, 7 => 2, 12 => 15, 15 => 12, _ => return None };
            right = None;
        }
        let difference = plus(a, times(b, u64::MAX));
        if width == Width::Qword && !whole(&difference) { return None; }
        let mut step = 0u64;
        for z in (0..16).filter(|&z| difference.0[z] & width.mask() != 0) {
            if kept(z) { continue; }
            let g = gain(z)?;
            if g.0 != [0; 16] { return None; }
            step = step.wrapping_add(difference.0[z].wrapping_mul(g.1));
        }
        let step = match step & width.mask() { 1 => 1, s if s == width.mask() => u64::MAX, _ => return None };
        let order = match (cc, step) {
            (5, _) => None,
            (2, 1) => Some(6),
            (7, u64::MAX) => Some(3),
            (12, 1) => Some(14),
            (15, u64::MAX) => Some(13),
            _ => return None,
        };
        let order = match order {
            None => None,
            Some(cc) => {
                if !fixed(&b) { return None; }
                let limit = match right {
                    Some(v @ Operand::Immediate(_)) => v,
                    _ if b.0 == [0; 16] => Operand::Immediate(b.1 & width.mask()),
                    _ => {
                        let r = (0..16).find(|&r| b.0[r] != 0)?;
                        if b != (std::array::from_fn(|x| u64::from(x == r)), 0) { return None; }
                        Operand::Register(Register { index: r as u8, high: false })
                    }
                };
                // The comparison sign-extends a doubleword at most.
                if matches!(limit, Operand::Immediate(v) if v > i32::MAX as u64) { return None; }
                Some((a, limit, cc))
            }
        };
        Some(Self { length: body.len() as u32 + 1, change, narrow, width, difference, step, order })
    }

    /// The sums that need the triangular number of the count.
    pub(super) fn series(&self) -> bool { self.change.iter().any(|c| matches!(c, Change::Gains(_, false))) }

    /// The laps from these registers, if the closed form covers them.
    pub(super) fn count(&self, registers: &[u64; 16]) -> Option<u64> {
        let laps = 1u64.wrapping_sub(self.step.wrapping_mul(at(self.difference, registers))) & self.width.mask();
        if let Some((a, b, cc)) = self.order {
            let b = match b { Operand::Register(r) => registers[usize::from(r.index)], Operand::Immediate(v) => v, _ => return None };
            if !holds(cc, self.width, at(a, registers), b) { return None; }
        }
        (1..=self.most()).contains(&laps).then_some(laps)
    }

    /// The registers after `laps` laps, except those computed anew.
    pub(super) fn advance(&self, registers: &mut [u64; 16], laps: u64) {
        let start = *registers;
        let pairs = (u128::from(laps) * u128::from(laps.wrapping_sub(1)) / 2) as u64;
        for r in 0..16 {
            let Change::Gains(g, _) = self.change[r] else { continue };
            let mut sum = start[r].wrapping_add(laps.wrapping_mul(at(g, &start)));
            for z in (0..16).filter(|&z| g.0[z] != 0) {
                if let Change::Gains(h, _) = self.change[z] {
                    sum = sum.wrapping_add(pairs.wrapping_mul(g.0[z]).wrapping_mul(at(h, &start)));
                }
            }
            registers[r] = if laps != 0 && self.narrow & 1 << r != 0 { sum & 0xffff_ffff } else { sum };
        }
    }

    /// The same as operations: the count and its bounds, the registers,
    /// and the work of all laps. No flag of the loop is known after them.
    pub(super) fn emit(&self, spare: &Spare, out: &mut Vec<Micro>) -> Option<()> {
        use Operand::{Immediate, Register as Reg};
        let register = |index| Register { index, high: false };
        let (m, t) = (spare.count, spare.scratch);
        let add = |w, d: u8, x: u8| Op::Address(w, register(d), Address {
            base: Some(d), index: Some(x), scale: 0, displacement: 0, rip: false, segment: Segment::Flat, narrow: false,
        });
        let offset = |w, d: u8, b: u8, k: i32| Op::Address(w, register(d), Address {
            base: Some(b), index: None, scale: 0, displacement: k, rip: false, segment: Segment::Flat, narrow: false,
        });
        let sum = |w: Width, d: u8, s: Sum, push: &mut dyn FnMut(Op)| {
            for x in 0..16u8 {
                match least(s.0[usize::from(x)], w) {
                    0 => {}
                    1 => push(add(w, d, x)),
                    k => {
                        push(Op::Product(w, register(t), Reg(register(x)), Immediate(k)));
                        push(add(w, d, t));
                    }
                }
            }
            match least(s.1, w) {
                0 => {}
                k => match i32::try_from(k as i64) {
                    Ok(k) => push(offset(w, d, d, k)),
                    Err(_) => {
                        push(Op::Move(w, register(t), Immediate(k)));
                        push(add(w, d, t));
                    }
                },
            }
        };
        let clear = |d: u8| Op::Move(Width::Qword, register(d), Immediate(0));
        // Bounds first; each comparison guards the operation after it.
        let begin = out.len();
        let mut push = |op: Op| out.push(Micro::plain(op));
        push(clear(m));
        sum(self.width, m, plus(times(self.difference, self.step.wrapping_neg()), ([0; 16], 1)), &mut push);
        push(offset(Width::Qword, t, m, -1));
        push(Op::Arithmetic(Alu::Compare, Width::Qword, register(t), Immediate(self.most() - 1)));
        if let Some((a, b, _)) = self.order {
            // The scratch register serves the terms, so the sum has to be
            // one register and a constant.
            let mut one = (0..16u8).filter(|&r| a.0[usize::from(r)] & self.width.mask() != 0);
            let (r, None) = (one.next()?, one.next()) else { return None };
            if a.0[usize::from(r)] & self.width.mask() != 1 { return None; }
            let k = i32::try_from(least(a.1, self.width) as i64).ok()?;
            push(offset(self.width, t, r, k));
            push(Op::Arithmetic(Alu::Compare, self.width, register(t), b));
        }
        if let Some((expected, _, _)) = spare.series {
            push(Op::Arithmetic(Alu::Compare, Width::Qword, register(expected), Reg(register(m))));
        }
        let width = |r: usize| if self.narrow & 1 << r != 0 { Width::Dword } else { Width::Qword };
        // `d` gains `k` times the product of the count, or of its pairs,
        // and a sum of words no lap writes.
        let scaled = |w: Width, d: u8, by: u8, k: u64, s: Sum, push: &mut dyn FnMut(Op)| {
            let mut term = |x: Operand, c: u64| {
                let c = least(c.wrapping_mul(k), w);
                if c == 0 { return; }
                match x {
                    Immediate(_) => push(Op::Product(w, register(t), Reg(register(by)), Immediate(c))),
                    x => {
                        push(Op::Product(w, register(t), Reg(register(by)), x));
                        if c != 1 { push(Op::Product(w, register(t), Reg(register(t)), Immediate(c))); }
                    }
                }
                push(add(w, d, t));
            };
            for x in 0..16u8 { term(Reg(register(x)), s.0[usize::from(x)]); }
            term(Immediate(1), s.1);
        };
        // A register that gains others needs their words at the start.
        for first in [false, true] {
            for r in 0..16u8 {
                let Change::Gains(g, simple) = self.change[usize::from(r)] else { continue };
                if simple != first { continue; }
                let w = width(r.into());
                if !first {
                    let (_, pairs, _) = spare.series?;
                    for z in 0..16 {
                        if let Change::Gains(h, _) = self.change[z] { scaled(w, r, pairs, g.0[z], h, &mut push); }
                    }
                }
                scaled(w, r, m, 1, g, &mut push);
                if w == Width::Dword { push(offset(w, r, r, 0)); }
            }
        }
        for r in 0..16u8 {
            match self.change[usize::from(r)] {
                Change::Anew(Value::Known(v)) => push(Op::Move(Width::Qword, register(r), Immediate(v))),
                Change::Anew(Value::Sum { terms, mut constant, .. }) => {
                    for z in 0..16 {
                        if let Change::Gains(g, _) = self.change[z] { constant = constant.wrapping_sub(terms[z].wrapping_mul(g.1)); }
                    }
                    push(clear(r));
                    sum(width(r.into()), r, (terms, constant), &mut push);
                }
                _ => {}
            }
        }
        if let Some((expected, pairs, d)) = spare.series {
            // From m to m + d the pairs grow by d m + d (d - 1) / 2.
            push(Op::Product(Width::Qword, register(t), Reg(register(m)), Immediate(d as u64)));
            push(add(Width::Qword, pairs, t));
            let rest = i32::try_from(i128::from(d) * (i128::from(d) - 1) / 2).ok()?;
            push(offset(Width::Qword, pairs, pairs, rest));
            push(offset(Width::Qword, expected, expected, i32::try_from(d).ok()?));
        }
        push(Op::Product(Width::Qword, register(t), Reg(register(m)), Immediate(self.length.into())));
        push(add(Width::Qword, spare.work, t));
        push(Op::Arithmetic(Alu::Compare, Width::Qword, register(m), Immediate(0)));
        out.last_mut()?.dirty = ARITHMETIC;
        let mut held = [Some(6), self.order.map(|o| o.2), spare.series.map(|_| 4)].into_iter().flatten();
        for k in begin..out.len() - 1 {
            if let Op::Arithmetic(Alu::Compare, ..) = out[k].op { out[k + 1].guard = Some((held.next()?, true)); }
        }
        Some(())
    }
}
