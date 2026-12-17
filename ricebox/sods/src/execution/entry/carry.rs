//! Repeated ADC/SBB effects on a decoded register slice and its carry bit.
//! The caller proves that a source is invariant, or is the destination slice.
use crate::{cpu::CF, x86::{Alu, Width}};

#[derive(Clone, Copy)]
pub(super) enum CarrySource {
    Destination,
    Invariant(u64),
}

impl CarrySource {
    pub(super) fn operand(self, destination: u64) -> u64 {
        match self {
            Self::Destination => destination,
            Self::Invariant(value) => value,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CarryWord {
    pub(super) value: u64,
    carry: u64,
}

impl CarryWord {
    pub(super) fn read(value: u64, flags: u64) -> Self {
        Self { value, carry: flags & CF }
    }

    pub(super) fn flags(self, flags: u64) -> u64 {
        (flags & !CF) | self.carry
    }

    pub(super) fn advance(self, op: Alu, width: Width, source: CarrySource, count: u32) -> Self {
        if count == 0 {
            return self;
        }
        let mask = width.mask();
        let a = self.value & mask;
        match (op, source) {
            (Alu::Adc, CarrySource::Destination) => {
                // ADC r,r rotates left through CF. Keep CF separate even
                // in the 65-bit case so the shifts fit ordinary u64 values.
                let bits = width.bits();
                let shift = count % (bits + 1);
                if shift == 0 {
                    return Self { value: a, carry: self.carry };
                }
                let value = a.checked_shl(shift).unwrap_or(0)
                    | (self.carry << (shift - 1))
                    | a.checked_shr(bits + 1 - shift).unwrap_or(0);
                Self { value: value & mask, carry: (a >> (bits - shift)) & CF }
            }
            (Alu::Sbb, CarrySource::Destination) => {
                // x - x - CF leaves the borrow unchanged.
                Self { value: 0u64.wrapping_sub(self.carry) & mask, carry: self.carry }
            }
            (Alu::Adc | Alu::Sbb, CarrySource::Invariant(b)) => {
                self.advance_invariant(a, b & mask, mask, width, op == Alu::Sbb, count)
            }
            _ => unreachable!("only ADC and SBB consume this recurrence"),
        }
    }

    fn advance_invariant(self, a: u64, b: u64, mask: u64, width: Width, subtract: bool, count: u32) -> Self {
        // Complementing the SBB destination turns borrow into carry.
        let invert = if subtract { mask } else { 0 };
        let x = a ^ invert;
        let c = self.carry;
        if count == 1 {
            // No normalized end-around state exists before the first step.
            let sum = u128::from(x) + u128::from(c) + u128::from(b);
            return Self { value: (sum as u64 ^ invert) & mask, carry: u64::from(sum > u128::from(mask)) };
        }
        // M = 2^w - 1 and y = x + CF. Each step sends y to
        // y + b - M * [y + b > M]. All nonfixed states enter 1..=M.
        // Recover x and CF separately with the last addition.
        if (x == 0 && c == 0 && b == 0) || (x == mask && c == 1 && b == mask) {
            return Self { value: a, carry: c };
        }
        let k = u64::from(count - 1);
        let y = if width == Width::Qword {
            // End-around carry avoids u128 division in Wasm.
            let sum = u128::from(x) + u128::from(c) + u128::from(b) * u128::from(k);
            let (low, overflow) = (sum as u64).overflowing_add((sum >> 64) as u64);
            low + u64::from(overflow)
        } else {
            1 + (x + c + b * k - 1) % mask
        };
        Self { value: (y.wrapping_add(b) ^ invert) & mask, carry: u64::from(y > mask - b) }
    }
}
