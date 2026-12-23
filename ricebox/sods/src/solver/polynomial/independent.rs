//! A coordinate disjoint from the guard and the other updates need not
//! be polynomial. Close its own transfer under repetition. Never discard
//! a dependency merely because the destination is absent from a guard.
use super::{Alu, Cpu, Register, RegisterEffect as Effect, RegisterValue as Value, Step, Width};
use crate::arch::x86::CF;

/// An isolated bitwise prefix and a whole lap use the same affine bit map.
#[derive(Clone, Copy)]
pub(super) struct Bits {
    keep: u64,
    flip: u64,
}

impl Bits {
    pub(super) fn identity(w: Width) -> Self { Self { keep: w.mask(), flip: 0 } }

    pub(super) fn append(&mut self, op: Alu, width: Width, value: u64, count: u32) {
        let x = value & width.mask();
        match op {
            Alu::And => { self.keep &= x; self.flip &= x; }
            Alu::Or => { self.keep &= !x; self.flip |= x; }
            Alu::Xor => if count & 1 != 0 { self.flip ^= x; },
            _ => unreachable!(),
        }
    }

    pub(super) fn apply(self, x: u64, n: u32) -> u64 {
        let change = if n & 1 == 0 { self.flip & !self.keep } else { self.flip };
        (x & self.keep) ^ change
    }
}

pub(super) enum Independent {
    Bits { dst: Register, width: Width, map: Bits },
    Carry { effect: Effect, count: u32 },
}

impl Independent {
    pub(super) fn handles(effect: Effect) -> bool {
        matches!(
            effect,
            Effect::Arithmetic(Alu::Adc | Alu::Sbb, ..)
                | Effect::Arithmetic(Alu::And | Alu::Or | Alu::Xor, _, _, Value::Immediate(_))
        )
    }

    pub(super) fn collect(steps: &[Step], written: u16, projected: u16) -> Option<Vec<Self>> {
        let isolated = |effect| {
            Self::handles(effect)
                && !matches!(effect, Effect::Arithmetic(_,_,r,_) if projected & (1<<r.index) != 0)
        };
        let mut parts = Vec::new();
        let mut separate = 0u16;
        let mut carry = false;
        for step in steps.iter().filter(|s| isolated(s.effect)) {
            let Effect::Arithmetic(op, width, dst, src) = step.effect else { unreachable!() };
            separate |= 1 << dst.index;
            if matches!(op, Alu::Adc | Alu::Sbb) {
                if carry || matches!(src, Value::Register(r) if r != dst && written & (1 << r.index) != 0) {
                    return None;
                }
                carry = true;
                parts.push(Self::Carry { effect: step.effect, count: step.count });
                continue;
            }
            let Value::Immediate(x) = src else { return None };
            let i = parts.iter().position(|p| matches!(p, Self::Bits {dst: r, ..} if *r == dst)).unwrap_or_else(
                || {
                    parts.push(Self::Bits { dst, width, map: Bits::identity(width) });
                    parts.len() - 1
                },
            );
            let Self::Bits { width: w, map, .. } = &mut parts[i] else { unreachable!() };
            if *w != width { return None; }
            map.append(op, width, x, step.count);
        }
        if separate == 0 {
            return Some(parts);
        }
        for step in steps {
            let e = step.effect;
            if !matches!(e, Effect::Arithmetic(Alu::Adc | Alu::Sbb, ..))
                && carry
                && e.written_arithmetic_flags() & CF != 0
            {
                return None;
            }
            if isolated(e) {
                continue;
            }
            if e.registers() & separate != 0 {
                return None;
            }
        }
        Some(parts)
    }

    pub(super) fn advance(&self, cpu: &mut Cpu, laps: u32) {
        match *self {
            // f(x) = (x & keep) ^ flip. Overwritten bits keep the final
            // assignment. Toggled bits cancel in pairs.
            Self::Bits { dst, width, map } => {
                cpu.write(dst, width, map.apply(cpu.read(dst, width), laps));
            }
            Self::Carry { effect, count } => {
                // Covered operations are bounded by the paid u32 grant.
                effect.apply_run(cpu, 0, count * laps);
            }
        }
    }
}
