//! The first cut family is translation of one word with an independent
//! decrementing clock. The input here is decoded meaning, not opcode bytes.
use crate::x86::{Alu, Instruction, Operand, Register, Width};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Translation {
    pub register: Register,
    pub width: Width,
    // Keep the producer as well as its additive effect: ADD and SUB with
    // the same difference need not produce the same architectural flags.
    pub producer: Alu,
    pub operand: u64,
}

impl Translation {
    pub(crate) fn from_meaning(producer: Alu, width: Width, register: Register, operand: Operand) -> Option<Self> {
        let Operand::Immediate(operand) = operand else { return None };
        if !matches!(producer, Alu::Add | Alu::Sub)
            || !matches!(width, Width::Dword | Width::Qword) || register.high
        {
            return None;
        }
        Some(Self { register, width, producer, operand })
    }

    pub(crate) fn by(self, value: u64, count: u64) -> u64 {
        let delta = self.operand.wrapping_mul(count);
        let next = if self.producer == Alu::Add { value.wrapping_add(delta) } else { value.wrapping_sub(delta) };
        next & self.width.mask()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Countdown {
    pub register: Register,
    pub width: Width,
}

impl Countdown {
    pub(crate) fn from_decoded(instruction: Instruction) -> Option<Self> {
        let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword),
            Operand::Register(register), Operand::Immediate(1)) = instruction else { return None };
        (!register.high && register.index < 16).then_some(Self { register, width })
    }
}

/// The first certificate covers the default legacy prefix domain and one
/// optional REX. This is an encoding premise, not an entry-state premise.
pub(crate) fn prefix_domain(bytes: &[u8]) -> bool {
    let after_rex = usize::from(matches!(bytes.first(), Some(0x40..=0x4f)));
    bytes.get(after_rex).is_some_and(|b| !matches!(b,
        0x26 | 0x2e | 0x36 | 0x3e | 0x40..=0x4f |
        0x64..=0x67 | 0xf0 | 0xf2 | 0xf3))
}
