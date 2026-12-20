//! Bind the action, position and literal operands when a start is admitted.
//! Conditions, effective addresses and permissions stay dynamic.
use crate::{
    cpu::effect::{RegisterEffect, RegisterValue},
    rule::Rule,
    x86::{Address, Alu, Instruction, Register, Width},
};

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Nop,
    Carry(bool),
    ByteSwap(Width, Register),
    Move(Width, Register, RegisterValue),
    Arithmetic(Alu, Width, Register, RegisterValue),
    Address(Width, Register, Address, u64),
    Branch { cc: Option<u8>, pc: u64, len: u8, target: u64 },
    Operands,
    Stack,
    Vector,
    Scalar,
    Boundary,
}

impl Step {
    pub(crate) fn new(pc: u64, rule: &Rule) -> Self {
        if !rule.can_chain() {
            return Self::Boundary;
        }
        let next = pc.wrapping_add(u64::from(rule.length));
        match RegisterEffect::from_decoded(rule.instruction) {
            Some(RegisterEffect::Nop) => Self::Nop,
            Some(RegisterEffect::Carry(b)) => Self::Carry(b),
            Some(RegisterEffect::Move(w, dst, v)) => Self::Move(w, dst, v),
            Some(RegisterEffect::Arithmetic(op, w, dst, v)) => Self::Arithmetic(op, w, dst, v),
            Some(RegisterEffect::Address(w, dst, a)) => Self::Address(w, dst, a, next),
            Some(RegisterEffect::Branch { cc, displacement }) =>
                Self::Branch { cc, pc, len: rule.length, target: next.wrapping_add_signed(displacement) },
            _ => match rule.instruction {
                Instruction::ByteSwap(w, r) => Self::ByteSwap(w, r),
                Instruction::Mov(..) | Instruction::Alu(..) => Self::Operands,
                Instruction::Nop | Instruction::Carry(..) | Instruction::Lea(..)
                | Instruction::Jump(..) | Instruction::Branch(..)
                | Instruction::System(..) | Instruction::Syscall | Instruction::String { .. } => unreachable!(),
                Instruction::Mmx(..)
                | Instruction::VectorHalf(..)
                | Instruction::VectorSelect(..)
                | Instruction::VectorShift(..)
                | Instruction::VectorShuffle(..)
                | Instruction::SignedIntToDouble(..)
                | Instruction::StoreMxcsr(..)
                | Instruction::CompareDoubles(..)
                | Instruction::MaxDouble(..)
                | Instruction::TruncateDouble(..)
                | Instruction::NormalScalarMath(..)
                | Instruction::VectorLoad(..)
                | Instruction::VectorStore(..)
                | Instruction::VectorLow(..)
                | Instruction::VectorScalar(..)
                | Instruction::VectorBinary(..)
                | Instruction::VectorMask(..) => Self::Vector,
                Instruction::Call(..)
                | Instruction::Indirect(..)
                | Instruction::Return(..)
                | Instruction::Push(..)
                | Instruction::Pop(..)
                | Instruction::PushFlags(..)
                | Instruction::Leave(..) => Self::Stack,
                Instruction::BitTest(..)
                | Instruction::Direction(..)
                | Instruction::ComplementCarry
                | Instruction::Exchange(..)
                | Instruction::CompareExchange(..)
                | Instruction::ExchangeAdd(..)
                | Instruction::Extend(..)
                | Instruction::Conditional(..)
                | Instruction::Set(..)
                | Instruction::Multiply(..)
                | Instruction::WideMultiply(..)
                | Instruction::Divide(..)
                | Instruction::ExtendHigh(..)
                | Instruction::BitScan(..)
                | Instruction::PopCount(..)
                | Instruction::DoubleShift(..)
                | Instruction::Shift(..) => Self::Scalar,
            },
        }
    }
}
