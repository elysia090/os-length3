//! Decoded instructions to `ir` operations: the register semantics of x86.
use super::decode::{Address, Instruction, Operand, Width};
use crate::ir::{Op, Update};

impl Op {
    /// The operation an instruction performs on the registers. At most one
    /// source is memory.
    pub(crate) fn lower(instruction: Instruction) -> Option<Self> {
        Some(match instruction {
            Instruction::Nop => Self::Nop,
            Instruction::Carry(on) => Self::Carry(on),
            Instruction::Indirect(false, Operand::Register(r)) => Self::Jump(r),
            Instruction::Lea(w, r, a) => Self::Address(w, r, a),
            Instruction::Mov(w, Operand::Register(r), v) => Self::Move(w, r, v),
            Instruction::Alu(op, w, Operand::Register(r), v) => Self::Arithmetic(op, w, r, v),
            Instruction::Multiply(w, r, a, b) => Self::Product(w, r, a, b),
            Instruction::Exchange(w, Operand::Register(a), Operand::Register(b)) => Self::Exchange(w, a, b),
            Instruction::Extend(width, from, signed, dst, src) =>
                Self::Extend { width, from, signed, dst, src },
            Instruction::Shift(op, w, Operand::Register(r), Operand::Immediate(n)) =>
                Self::Shift(op, w, r, (n as u8) & if w == Width::Qword { 63 } else { 31 }),
            Instruction::ByteSwap(w, r) => Self::ByteSwap(w, r),
            Instruction::Conditional(cc, w, r, v) => Self::Select(cc, w, r, v),
            Instruction::Set(cc, Operand::Register(r)) => Self::Set(cc, r),
            Instruction::BitScan(reverse, w, r, v) => Self::BitScan(reverse, w, r, v),
            Instruction::PopCount(w, r, v) => Self::PopCount(w, r, v),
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
            Self::Move(w, r, v) => Instruction::Mov(w, Operand::Register(r), v),
            Self::Arithmetic(op, w, r, v) => Instruction::Alu(op, w, Operand::Register(r), v),
            Self::Product(w, r, a, b) => Instruction::Multiply(w, r, a, b),
            Self::Exchange(w, a, b) => Instruction::Exchange(w, Operand::Register(a), Operand::Register(b)),
            Self::Extend { width, from, signed, dst, src } =>
                Instruction::Extend(width, from, signed, dst, src),
            Self::Shift(op, w, r, n) => Instruction::Shift(op, w, Operand::Register(r), Operand::Immediate(n.into())),
            Self::ByteSwap(w, r) => Instruction::ByteSwap(w, r),
            Self::Select(cc, w, r, v) => Instruction::Conditional(cc, w, r, v),
            Self::Set(cc, r) => Instruction::Set(cc, Operand::Register(r)),
            Self::BitScan(reverse, w, r, v) => Instruction::BitScan(reverse, w, r, v),
            Self::PopCount(w, r, v) => Instruction::PopCount(w, r, v),
            Self::Branch { cc: Some(cc), displacement } => Instruction::Branch(cc, displacement),
            Self::Branch { cc: None, displacement } => Instruction::Jump(displacement),
        }
    }
}

impl Update {
    /// The update an instruction makes to its destination, with the other operand.
    pub(crate) fn lower(instruction: Instruction) -> Option<(Self, Width, Operand, Operand)> {
        Some(match instruction {
            Instruction::Alu(op, w, dst, src) => (Self::Arithmetic(op), w, dst, src),
            Instruction::BitTest(op, w, dst, src) => (Self::Bit(op), w, dst, src),
            Instruction::Shift(op, w, dst, src) => (Self::Shift(op), w, dst, src),
            Instruction::RotateCarry(right, w, dst, src) => (Self::RotateCarry(right), w, dst, src),
            Instruction::Exchange(w, dst, src) => (Self::Exchange, w, dst, src),
            Instruction::ExchangeAdd(w, dst, src) => (Self::ExchangeAdd, w, dst, Operand::Register(src)),
            Instruction::CompareExchange(w, dst, src) => (Self::CompareExchange, w, dst, Operand::Register(src)),
            _ => return None,
        })
    }

    /// The same, when the destination is a word of memory that it changes.
    pub(crate) fn memory(instruction: Instruction) -> Option<(Self, Width, Address, Operand)> {
        match Self::lower(instruction)? {
            (update, w, Operand::Memory(a), src) if update.writes() => Some((update, w, a, src)),
            _ => None,
        }
    }
}
