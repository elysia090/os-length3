//! Decoded instructions to `ir` operations: the register semantics of x86.
use super::decode::{Instruction, Operand, Width};
use crate::ir::{Op, Value};

impl Op {
    /// The operation an instruction performs, when all its operands are
    /// registers or literals.
    pub(crate) fn lower(instruction: Instruction) -> Option<Self> {
        let src = Value::register_or_immediate;
        Some(match instruction {
            Instruction::Nop => Self::Nop,
            Instruction::Carry(on) => Self::Carry(on),
            Instruction::Indirect(false, Operand::Register(r)) => Self::Jump(r),
            Instruction::Lea(w, r, a) => Self::Address(w, r, a),
            Instruction::Mov(w, Operand::Register(r), v) => Self::Move(w, r, src(v)?),
            Instruction::Alu(op, w, Operand::Register(r), v) => Self::Arithmetic(op, w, r, src(v)?),
            Instruction::Multiply(w, r, a, b) => Self::Product(w, r, src(a)?, src(b)?),
            Instruction::Exchange(w, Operand::Register(a), Operand::Register(b)) => Self::Exchange(w, a, b),
            Instruction::Extend(width, from, signed, dst, Operand::Register(src)) =>
                Self::Extend { width, from, signed, dst, src },
            Instruction::Shift(op, w, Operand::Register(r), Operand::Immediate(n)) =>
                Self::Shift(op, w, r, (n as u8) & if w == Width::Qword { 63 } else { 31 }),
            Instruction::ByteSwap(w, r) => Self::ByteSwap(w, r),
            Instruction::Branch(cc, displacement) => Self::Branch { cc: Some(cc), displacement },
            Instruction::Jump(displacement) => Self::Branch { cc: None, displacement },
            _ => return None,
        })
    }

    /// The instruction an operation came from, up to operand spelling.
    pub(crate) fn instruction(self) -> Instruction {
        match self {
            Self::Nop => Instruction::Nop,
            Self::Carry(on) => Instruction::Carry(on),
            Self::Jump(r) => Instruction::Indirect(false, Operand::Register(r)),
            Self::Address(w, r, a) => Instruction::Lea(w, r, a),
            Self::Move(w, r, v) => Instruction::Mov(w, Operand::Register(r), v.operand()),
            Self::Arithmetic(op, w, r, v) => Instruction::Alu(op, w, Operand::Register(r), v.operand()),
            Self::Product(w, r, a, b) => Instruction::Multiply(w, r, a.operand(), b.operand()),
            Self::Exchange(w, a, b) => Instruction::Exchange(w, Operand::Register(a), Operand::Register(b)),
            Self::Extend { width, from, signed, dst, src } =>
                Instruction::Extend(width, from, signed, dst, Operand::Register(src)),
            Self::Shift(op, w, r, n) => Instruction::Shift(op, w, Operand::Register(r), Operand::Immediate(n.into())),
            Self::ByteSwap(w, r) => Instruction::ByteSwap(w, r),
            Self::Branch { cc: Some(cc), displacement } => Instruction::Branch(cc, displacement),
            Self::Branch { cc: None, displacement } => Instruction::Jump(displacement),
        }
    }
}
