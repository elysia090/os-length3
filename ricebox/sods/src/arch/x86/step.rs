//! Bind the action, position and literal operands when a start is admitted.
//! Conditions, effective addresses and permissions stay dynamic.
use crate::{
    arch::x86::effect::{RegisterEffect, RegisterValue},
    exec::rules::Rule,
    arch::x86::decode::{Address, Alu, Instruction, Register, Width},
};

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Nop,
    Carry(bool),
    ByteSwap(Width, Register),
    Move(Width, Register, RegisterValue),
    Arithmetic(Alu, Width, Register, RegisterValue),
    Address(Width, Register, Address, u64),
    Branch { cc: Option<u8>, target: u64 },
    Decoded(Family, Instruction),
}

#[derive(Clone, Copy)]
pub(crate) enum Family {
    Operands,
    Stack,
    Vector,
    Scalar,
    Boundary,
}

impl Step {
    pub(crate) fn new(pc: u64, rule: &Rule) -> Self {
        if !rule.can_chain() {
            return Self::Decoded(Family::Boundary, rule.instruction);
        }
        let next = pc.wrapping_add(u64::from(rule.length));
        match RegisterEffect::from_decoded(rule.instruction) {
            Some(RegisterEffect::Nop) => Self::Nop,
            Some(RegisterEffect::Carry(b)) => Self::Carry(b),
            Some(RegisterEffect::Move(w, dst, v)) => Self::Move(w, dst, v),
            Some(RegisterEffect::Arithmetic(op, w, dst, v)) => Self::Arithmetic(op, w, dst, v),
            Some(RegisterEffect::Address(w, dst, a)) => Self::Address(w, dst, a, next),
            Some(RegisterEffect::Branch { cc, displacement }) =>
                Self::Branch { cc, target: next.wrapping_add_signed(displacement) },
            _ => Self::Decoded(match rule.instruction {
                Instruction::ByteSwap(w, r) => return Self::ByteSwap(w, r),
                Instruction::Mov(..) | Instruction::Alu(..) => Family::Operands,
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
                | Instruction::MinDouble(..)
                | Instruction::ScalarFloat(..)
                | Instruction::ShuffleMemory(..)
                | Instruction::InsertWord(..)
                | Instruction::TruncateDouble(..)
                | Instruction::NormalScalarMath(..)
                | Instruction::VectorLoad(..)
                | Instruction::VectorStore(..)
                | Instruction::VectorLow(..)
                | Instruction::VectorScalar(..)
                | Instruction::VectorBinary(..)
                | Instruction::VectorMask(..) => Family::Vector,
                Instruction::Call(..)
                | Instruction::Indirect(..)
                | Instruction::Return(..)
                | Instruction::Push(..)
                | Instruction::Pop(..)
                | Instruction::PushFlags(..)
                | Instruction::Leave(..) => Family::Stack,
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
                | Instruction::Shift(..) => Family::Scalar,
            }, rule.instruction),
        }
    }

    /// The planner needs the original instruction. Only one representation
    /// of its operands is stored in the execution row.
    pub(crate) fn instruction(self, next: u64) -> Instruction {
        use crate::{arch::x86::effect::RegisterValue as V, arch::x86::decode::Operand as O};
        let operand = |v| match v {
            V::Register(r) => O::Register(r),
            V::Immediate(x) => O::Immediate(x),
        };
        match self {
            Self::Nop => Instruction::Nop,
            Self::Carry(b) => Instruction::Carry(b),
            Self::ByteSwap(w, r) => Instruction::ByteSwap(w, r),
            Self::Move(w, dst, v) => Instruction::Mov(w, O::Register(dst), operand(v)),
            Self::Arithmetic(op, w, dst, v) => Instruction::Alu(op, w, O::Register(dst), operand(v)),
            Self::Address(w, dst, a, _) => Instruction::Lea(w, dst, a),
            Self::Branch { cc, target } => {
                let d = target.wrapping_sub(next) as i64;
                cc.map_or(Instruction::Jump(d), |cc| Instruction::Branch(cc, d))
            }
            Self::Decoded(_, ins) => ins,
        }
    }
}
