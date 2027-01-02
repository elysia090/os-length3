//! Interpret the same register effects symbolically for every branch.
use super::{
    Alu, Divergence, FlagTest, Form, ONE, ObservedForm, OrderTest, Register, Op, Operand, Step,
    Shift, Width, ZF, forms,
};

// The ring stores untruncated words. A 32-bit test shifts its operands
// left by 32. A wide read after truncation needs an extra observation:
// end the silent interval before a discarded high bit could be consumed.
pub(super) struct Symbols {
    pub(super) forms: [Form; 16],
    pub(super) narrow: u16,
    pub(super) read: u16,
    pub(super) written: u16,
    // A projected coordinate is meaningful modulo mask+1. It can only
    // be observed after its actual AND has cleared the high bits.
    masks: [u64; 16],
    pub(super) projected: u16,
    cleared: u16,
    reduced_order: bool,
    last_zero: Option<Form>,
    // ZF is known but SF is not: a TEST against a low mask.
    zero_only: bool,
    // A producer that preserves CF can certify signed comparisons only.
    last_order: Option<([Form; 2], bool)>,
    pub(super) killed_flags: u64,
    // Registers of a GF(2) group, restored by their own transfer.
    pub(super) isolated: u16,
}
impl Symbols {
    pub(super) fn new(steps: &[Step], state: &[u64; 16]) -> Self {
        let mut s = Self {
            forms: std::array::from_fn(Form::variable),
            narrow: 0,
            read: 0,
            written: 0,
            masks: [u64::MAX; 16],
            projected: 0,
            cleared: 0,
            reduced_order: false,
            last_zero: None,
            zero_only: false,
            last_order: None,
            killed_flags: 0,
            isolated: 0,
        };
        // Include values crossing the backedge. A full-width live input
        // that does not fit gets its first lap executed by the CPU.
        for step in steps {
            match step.effect {
                Op::Address(w, d, _)
                | Op::Move(w, d, _)
                | Op::Shift(_, w, d, _)
                | Op::Product(w, d, ..) => s.width(d, w),
                Op::Arithmetic(op, w, d, _) if !matches!(op, Alu::Compare | Alu::Test) => {
                    s.width(d, w)
                }
                Op::Exchange(w, a, b) => {
                    s.width(a, w);
                    s.width(b, w);
                }
                _ => {}
            }
        }
        for (i, &word) in state.iter().enumerate() {
            if s.written & (1 << i) == 0 {
                s.forms[i] = Form::single(ONE, word);
            }
        }
        // Keep isolated bitwise updates on their existing exact transfer.
        // A coordinate also used by arithmetic can instead live in Z/2^q.
        let used = steps
            .iter()
            .filter(|s| !super::Independent::handles(s.effect))
            .fold(0, |bits, s| bits | s.effect.registers());
        for step in steps {
            // A register set to a word in the lap is a constant there.
            let constant = |r: Register| steps.iter().any(|s| matches!(s.effect, Op::Move(_, d, Operand::Immediate(_)) if d == r));
            if let Op::Arithmetic(Alu::And, w, r, v) = step.effect
                && used & (1 << r.index) != 0
                && !constant(r)
                && let Some(c) = Form::read(v, &s.forms).constant()
            {
                let mask = c & w.mask();
                if mask != 0 && mask < w.mask() && (mask + 1).is_power_of_two() {
                    s.masks[r.index as usize] = mask;
                    s.projected |= 1 << r.index;
                }
            }
        }
        s
    }
    /// These registers, which the lap does not write, are themselves and
    /// not their words.
    pub(super) fn name(&mut self, registers: u16) {
        for i in (0..16).filter(|i| registers & !self.written & 1 << i != 0) { self.forms[i] = Form::variable(i); }
    }
    pub(super) fn output_masks(&self) -> Option<&[u64; 16]> {
        (self.cleared == self.projected).then_some(&self.masks)
    }

    pub(super) fn restore_constants(&mut self) {
        for (i, form) in self.forms.iter_mut().enumerate() {
            if self.written & (1 << i) == 0 {
                *form = Form::variable(i);
            }
        }
    }
    fn width(&mut self, r: Register, width: Width) {
        let bit = 1u16 << r.index;
        self.written |= bit;
        self.narrow = (self.narrow & !bit) | if width == Width::Dword { bit } else { 0 };
    }
    pub(super) fn apply(&mut self, step: &Step, claims: &mut Vec<(u32, ObservedForm)>) -> Option<()> {
        // A GF(2) group has its own transfer; its flags are never read.
        if step.effect.registers() & self.isolated != 0 { return Some(()); }
        let written = step.effect.written_arithmetic_flags();
        self.killed_flags |= written;
        if written & ZF != 0 {
            self.last_zero = None;
            self.zero_only = false;
        }
        if written != 0 {
            self.last_order = None;
            self.reduced_order = false;
        }
        if self.projected & step.effect.registers() != 0 {
            return self.project(step);
        }
        if super::Independent::handles(step.effect) {
            // Its entire coordinate is restored by its own transfer.
            // No symbolic operand may read this value or the flags it sets.
            if let Op::Arithmetic(_, _, dst, _) = step.effect {
                self.narrow &= !(1 << dst.index);
            }
            return Some(());
        }
        let mut read = |w: Width, src: Operand| {
            if let Operand::Register(r) = src {
                self.read |= 1 << r.index;
            }
            let f = Form::read(src, &self.forms);
            if w == Width::Qword
                && let Operand::Register(r) = src
                && self.narrow & (1 << r.index) != 0
            {
                let overflow = OrderTest { bias: 0, reverse: false, want_less: true };
                let pair = Box::new([Form::single(ONE, u32::MAX.into()), f.clone()]);
                claims.push((step.ordinal, ObservedForm::Order(overflow, pair)));
            }
            f
        };
        let (w, dst, result) = match step.effect {
            Op::Nop | Op::Jump(_) => return Some(()),
            Op::Carry(_) => return None,
            Op::Address(w, dst, a) => {
                let reg = |index| Operand::Register(Register { index, high: false });
                let mut result = Form::single(ONE, a.displacement as i64 as u64);
                if a.rip {
                    result.add(ONE, step.end());
                } else if let Some(i) = a.base {
                    result.update(&read(w, reg(i)), false);
                }
                if let Some(i) = a.index {
                    result.update(&read(w, reg(i)).scale(1 << a.scale), false);
                }
                (w, dst, result)
            }
            Op::Exchange(w, a, b) => {
                let (x, y) = (read(w, Operand::Register(a)), read(w, Operand::Register(b)));
                self.forms[usize::from(b.index)] = x;
                self.width(b, w);
                (w, a, y)
            }
            Op::Move(w, dst, src) => (w, dst, read(w, src)),
            Op::Product(w, dst, a, b) => (w, dst, read(w, a).multiply(&read(w, b))?),
            // A multiplication by a power of two. What is shifted out goes
            // to CF, so only the result can be tested.
            Op::Shift(Shift::Left, w, dst, n) if n != 0 && u32::from(n) < w.bits() && step.count == 1 => {
                let form = read(w, Operand::Register(dst)).scale(1 << n);
                self.last_zero = Some(form.scale(1 << (64 - w.bits())));
                (w, dst, form)
            }
            Op::Arithmetic(op, w, dst, src) => {
                let mut lhs = read(w, Operand::Register(dst));
                let mut rhs = read(w, src);
                let prior = step.count - 1;
                let same = matches!(src, Operand::Register(r) if r == dst);
                if prior != 0 {
                    match (op, same) {
                        (Alu::Compare | Alu::Test | Alu::And | Alu::Or, _) => {}
                        (Alu::Add, true) => lhs = lhs.scale(1u64.checked_shl(prior).unwrap_or(0)),
                        (Alu::Sub | Alu::Xor, true) => lhs = Form::default(),
                        (Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec, _) => {
                            lhs.update(&rhs.scale(prior.into()), matches!(op, Alu::Sub | Alu::Dec))
                        }
                        (Alu::Neg | Alu::Not, _) if prior & 1 != 0 => {
                            lhs = lhs.scale(u64::MAX);
                            if op == Alu::Not {
                                lhs.add(ONE, u64::MAX);
                            }
                        }
                        (Alu::Neg | Alu::Not, _) => {}
                        _ => return None,
                    }
                    if same {
                        rhs = lhs.clone();
                    }
                }
                // x & (2^k - 1) == 0 exactly when x * 2^(64-k) == 0: a
                // residue guard, whose roots form one dyadic coset.
                if op == Alu::Test && prior == 0
                    && let Some(m) = rhs.constant().map(|c| c & w.mask())
                    && m != 0 && m.wrapping_add(1).is_power_of_two()
                {
                    self.last_zero = Some(lhs.scale(1u64 << (64 - m.count_ones())));
                    self.zero_only = true;
                    return Some(());
                }
                // Of two constants a logical operation is a constant.
                let folded = match (op, lhs.constant(), rhs.constant()) {
                    (Alu::And, Some(a), Some(b)) => Some(a & b),
                    (Alu::Or, Some(a), Some(b)) => Some(a | b),
                    (Alu::Xor, Some(a), Some(b)) => Some(a ^ b),
                    _ => None,
                }.filter(|_| prior == 0 && !same);
                if matches!(op, Alu::Xor | Alu::Test | Alu::Or | Alu::And) && !same && folded.is_none() {
                    return None;
                }
                if let Some(v) = folded { lhs = Form::single(ONE, v & w.mask()); }
                let scale = 1u64 << (64 - w.bits());
                if matches!(op, Alu::Compare | Alu::Sub) {
                    self.last_order = Some(([lhs.scale(scale), rhs.scale(scale)], true));
                } else if matches!(op, Alu::Inc | Alu::Dec) {
                    let step = if op == Alu::Inc { scale.wrapping_neg() } else { scale };
                    self.last_order = Some(([lhs.scale(scale), Form::single(ONE, step)], false));
                }
                match op {
                    Alu::Add | Alu::Inc => lhs.update(&rhs, false),
                    Alu::Compare | Alu::Sub | Alu::Dec => lhs.update(&rhs, true),
                    Alu::Neg | Alu::Not => {
                        lhs = lhs.scale(u64::MAX);
                        if op == Alu::Not {
                            lhs.add(ONE, u64::MAX);
                        }
                    }
                    Alu::Xor if folded.is_none() => lhs = Form::default(),
                    Alu::Xor | Alu::Test | Alu::Or | Alu::And => {}
                    _ => return None,
                }
                if written & ZF != 0 {
                    let result = lhs.scale(scale);
                    // Logical operations clear CF and OF, so each ordered
                    // condition is exactly the comparison with zero.
                    if matches!(op, Alu::And | Alu::Or | Alu::Xor | Alu::Test) {
                        self.last_order = Some(([result.clone(), Form::default()], true));
                    }
                    self.last_zero = Some(result);
                }
                if matches!(op, Alu::Compare | Alu::Test) {
                    return Some(());
                }
                (w, dst, lhs)
            }
            Op::Branch { .. } => return Some(()),
            Op::Extend { .. } | Op::Shift(..) | Op::ByteSwap(..) | Op::Select(..) | Op::Set(..)
            | Op::BitScan(..) | Op::PopCount(..) => return None,
        };
        if result.0.len() > forms::CAPACITY {
            return None;
        }
        self.forms[usize::from(dst.index)] = result;
        self.width(dst, w);
        Some(())
    }

    // Restrict a lossy coordinate to ring operations on itself and
    // comparisons with an invariant. Any escaping high bit rejects the lap.
    fn project(&mut self, step: &Step) -> Option<()> {
        let Op::Arithmetic(op, w, dst, src) = step.effect else { return None };
        let reverse = self.projected & (1 << dst.index) == 0;
        let (reg, other) = if reverse {
            let Operand::Register(r) = src else { return None };
            (r, Operand::Register(dst))
        } else {
            (dst, src)
        };
        let i = reg.index as usize;
        let mask = self.masks[i];
        if mask >= w.mask() {
            return None;
        }
        if let Operand::Register(r) = other {
            if self.written & (1 << r.index) != 0 {
                return None;
            }
            self.read |= 1 << r.index;
        }
        let value = Form::read(other, &self.forms).constant()? & w.mask();
        let mut rhs = value;
        match op {
            Alu::Add | Alu::Inc | Alu::Sub | Alu::Dec if !reverse => {
                let delta = value.wrapping_mul(u64::from(step.count));
                self.forms[i]
                    .add(ONE, if matches!(op, Alu::Sub | Alu::Dec) { delta.wrapping_neg() } else { delta });
                self.cleared &= !(1 << i);
                // The high bits of the intermediate sum and its flags are
                // unknown. Another producer must precede any live guard.
                return Some(());
            }
            Alu::And if !reverse && value == mask => {
                self.cleared |= 1 << i;
                rhs = 0;
            }
            Alu::Compare if self.cleared & (1 << i) != 0 => {}
            _ => return None,
        }
        // Align the residue to the high bits for the ordinary order clock.
        // Both operands are nonnegative signed words inside the mask. A
        // constant beyond it compares the same way with any residue as 0.
        self.reduced_order = true;
        let (mut a, mut b) = if rhs <= mask {
            let scale = 1u64 << mask.leading_zeros();
            (self.forms[i].scale(scale), Form::single(ONE, rhs * scale))
        } else {
            self.reduced_order = false;
            (Form::default(), Form::single(ONE, rhs << (64 - w.bits())))
        };
        if reverse {
            std::mem::swap(&mut a, &mut b);
        }
        self.last_order = Some(([a.clone(), b.clone()], true));
        a.update(&b, true);
        self.last_zero = Some(a);
        Some(())
    }

    pub(super) fn departure(&self, cc: u8, quiet_taken: bool) -> Option<ObservedForm> {
        let flags = FlagTest::for_condition(cc);
        let inverted = (cc & 1 != 0) ^ quiet_taken;
        if flags == FlagTest::Sign {
            if self.projected != 0 || self.zero_only {
                return None;
            }
            let test = OrderTest { bias: 1 << 63, reverse: false, want_less: !inverted };
            Some(ObservedForm::Order(test, Box::new([self.last_zero.clone()?, Form::default()])))
        } else if flags == FlagTest::Zero {
            let sense = if inverted { Divergence::Nonzero } else { Divergence::Zero };
            Some(ObservedForm::Zero(sense, self.last_zero.clone()?))
        } else {
            let (words, carry) = self.last_order.as_ref()?;
            if !carry && matches!(flags, FlagTest::Borrow | FlagTest::BorrowOrZero) {
                return None;
            }
            let mut test = OrderTest::from_flags(flags, inverted)?;
            if self.reduced_order {
                test.bias = 0;
            }
            Some(ObservedForm::Order(test, Box::new(words.clone())))
        }
    }
}
