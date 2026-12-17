//! Canonical register-only effects with an explicit destination and flags.
//! A decoder may produce other instructions; this representation is not a
//! decision that those instructions are invalid or intrinsically sequential.
use super::{ARITHMETIC, CF, Cpu, OF};
use crate::x86::{Alu, Operand, Register, Width};
#[cfg(any(target_arch = "wasm32", test))]
use crate::x86::Instruction;

#[derive(Clone, Copy)]
pub(crate) enum RegisterValue {
    Register(Register),
    Immediate(u64),
}

impl RegisterValue {
    pub(crate) fn register_or_immediate(operand: Operand) -> Option<Self> {
        match operand {
            Operand::Register(r) => Some(Self::Register(r)),
            Operand::Immediate(v) => Some(Self::Immediate(v)),
            Operand::Memory(_) => None,
        }
    }

    fn read(self, cpu: &Cpu, width: Width) -> u64 {
        match self {
            Self::Register(r) => cpu.read(r, width),
            Self::Immediate(v) => v & width.mask(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RegisterEffect {
    Move(Width, Register, RegisterValue),
    Arithmetic(Alu, Width, Register, RegisterValue),
    Product(Width, Register, RegisterValue, RegisterValue),
    Branch { cc: u8, displacement: i64 },
}

#[inline]
pub(crate) fn writes_destination(op: Alu) -> bool {
    !matches!(op, Alu::Compare | Alu::Test)
}

#[inline]
pub(super) fn arithmetic_flags_written(op: Alu) -> u64 {
    match op {
        Alu::Not => 0,
        Alu::Inc | Alu::Dec => ARITHMETIC & !CF,
        _ => ARITHMETIC,
    }
}

pub(super) const PRODUCT_FLAGS: u64 = CF | OF;

impl RegisterEffect {
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn from_decoded(instruction: Instruction) -> Option<Self> {
        let src = RegisterValue::register_or_immediate;
        Some(match instruction {
            Instruction::Mov(w, Operand::Register(r), v) => Self::Move(w, r, src(v)?),
            Instruction::Alu(op, w, Operand::Register(r), v) => Self::Arithmetic(op, w, r, src(v)?),
            Instruction::Multiply(w, r, a, b) => Self::Product(w, r, src(a)?, src(b)?),
            Instruction::Branch(cc, displacement) => Self::Branch { cc, displacement },
            _ => return None,
        })
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn written_arithmetic_flags(self) -> u64 {
        match self {
            Self::Move(..) | Self::Branch { .. } => 0,
            Self::Arithmetic(op, ..) => arithmetic_flags_written(op),
            Self::Product(..) => PRODUCT_FLAGS,
        }
    }

    /// The caller owns the paid PC transition. A taken edge remains
    /// distinguishable from fallthrough even at displacement zero.
    #[inline]
    pub(crate) fn apply(self, cpu: &mut Cpu, next: u64) -> Option<u64> {
        match self {
            Self::Move(w, dst, value) => cpu.write(dst, w, value.read(cpu, w)),
            Self::Arithmetic(op, w, dst, src) => {
                let a = cpu.read(dst, w);
                let b = src.read(cpu, w);
                let result = cpu.arithmetic(op, w, a, b);
                if writes_destination(op) { cpu.write(dst, w, result); }
            }
            Self::Product(w, dst, a, b) => cpu.write_signed_product(dst, w, a.read(cpu, w), b.read(cpu, w)),
            Self::Branch { cc, displacement } => return cpu.conditional_destination(cc, next, displacement),
        }
        None
    }
}
