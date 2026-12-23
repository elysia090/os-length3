//! Evidence for a run of identical instructions, independent of the lap.
use crate::execution::instruction_rules::EntryDecode;
#[cfg(test)]
use crate::{
    cpu::decode::{Alu, Instruction, Operand, Register, Width},
};

/// One decoder witness and a proposed contiguous repetition count. The count
/// grants nothing until the verifier compares the actual bytes of the run.
pub(crate) struct WitnessedRun {
    pub first: EntryDecode,
    pub count: u32,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Translation {
    pub register: Register,
    pub width: Width,
    // Keep the producer as well as its additive effect: ADD and SUB with
    // the same difference need not produce the same architectural flags.
    pub producer: Alu,
    pub operand: u64,
}

#[cfg(test)]
impl Translation {
    pub(crate) fn from_decoded(instruction: Instruction) -> Option<Self> {
        let Instruction::Alu(
            producer @ (Alu::Add | Alu::Sub),
            width @ (Width::Dword | Width::Qword),
            Operand::Register(register),
            Operand::Immediate(operand),
        ) = instruction
        else {
            return None;
        };
        (!register.high && register.index < 16).then_some(Self { register, width, producer, operand })
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Countdown {
    pub register: Register,
    pub width: Width,
}

#[cfg(test)]
impl Countdown {
    pub(crate) fn from_decoded(instruction: Instruction) -> Option<Self> {
        let Instruction::Alu(
            Alu::Dec,
            width @ (Width::Dword | Width::Qword),
            Operand::Register(register),
            Operand::Immediate(1),
        ) = instruction
        else {
            return None;
        };
        (!register.high && register.index < 16).then_some(Self { register, width })
    }
}

/// This certificate covers the default legacy prefix domain and one
/// optional REX. This is an encoding premise, not an entry-state premise.
pub(crate) fn prefix_domain(bytes: &[u8]) -> bool {
    let after_rex = usize::from(matches!(bytes.first(), Some(0x40..=0x4f)));
    bytes.get(after_rex).is_some_and(|b| {
        !matches!(b,
        0x26 | 0x2e | 0x36 | 0x3e | 0x40..=0x4f |
        0x64..=0x67 | 0xf0 | 0xf2 | 0xf3)
    })
}
