//! A coordinate disjoint from the guard and the other updates need not
//! be polynomial. Close its own transfer under repetition. Never discard
//! a dependency merely because the destination is absent from a guard.
use super::{Alu, Cpu, Register, RegisterEffect as Effect, RegisterValue as Value, Step, Width};
use crate::cpu::CF;

pub(super) enum Independent {
    Bits { dst: Register, width: Width, keep: u64, flip: u64 },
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
            let (mask, change) = match op {
                Alu::And => (x, 0),
                Alu::Or => (!x, x),
                Alu::Xor => (u64::MAX, if step.count & 1 == 1 { x } else { 0 }),
                _ => unreachable!(),
            };
            let i = parts.iter().position(|p| matches!(p, Self::Bits {dst: r, ..} if *r == dst)).unwrap_or_else(
                || {
                    parts.push(Self::Bits { dst, width, keep: width.mask(), flip: 0 });
                    parts.len() - 1
                },
            );
            let Self::Bits { width: w, keep, flip, .. } = &mut parts[i] else { unreachable!() };
            if *w != width {
                return None;
            }
            *keep &= mask;
            *flip = (*flip & mask) ^ change;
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
            Self::Bits { dst, width, keep, flip } => {
                let change = if laps & 1 == 0 { flip & !keep } else { flip };
                cpu.write(dst, width, (cpu.read(dst, width) & keep) ^ change);
            }
            Self::Carry { effect, count } => {
                // Covered operations are bounded by the paid u32 grant.
                effect.apply_run(cpu, 0, count * laps);
            }
        }
    }
}
