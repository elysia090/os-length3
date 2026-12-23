//! Canonical register-only effects with an explicit destination and flags.
//! A decoder may produce other instructions; this representation is not a
//! decision that those instructions are invalid or intrinsically sequential.
use super::{
    ARITHMETIC, CF, Cpu, OF,
    carry::{CarrySource, CarryWord},
};
use crate::arch::x86::decode::Instruction;
use crate::arch::x86::decode::{Address, Alu, Operand, Register, Width};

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

    pub(crate) fn read(self, cpu: &Cpu, width: Width) -> u64 {
        match self {
            Self::Register(r) => cpu.read(r, width),
            Self::Immediate(v) => v & width.mask(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RegisterEffect {
    Nop,
    Carry(bool),
    Jump(Register),
    Address(Width, Register, Address),
    Move(Width, Register, RegisterValue),
    Arithmetic(Alu, Width, Register, RegisterValue),
    Product(Width, Register, RegisterValue, RegisterValue),
    Branch { cc: Option<u8>, displacement: i64 },
}

#[inline]
pub(crate) fn writes_destination(op: Alu) -> bool {
    !matches!(op, Alu::Compare | Alu::Test)
}

#[inline]
pub(crate) fn arithmetic_flags_written(op: Alu) -> u64 {
    match op {
        Alu::Not => 0,
        Alu::Inc | Alu::Dec => ARITHMETIC & !CF,
        _ => ARITHMETIC,
    }
}

pub(crate) const PRODUCT_FLAGS: u64 = CF | OF;

impl RegisterEffect {
    pub(crate) fn from_decoded(instruction: Instruction) -> Option<Self> {
        let src = RegisterValue::register_or_immediate;
        Some(match instruction {
            Instruction::Nop => Self::Nop,
            Instruction::Carry(on) => Self::Carry(on),
            Instruction::Indirect(false, Operand::Register(r)) => Self::Jump(r),
            Instruction::Lea(w, r, a) => Self::Address(w, r, a),
            Instruction::Mov(w, Operand::Register(r), v) => Self::Move(w, r, src(v)?),
            Instruction::Alu(op, w, Operand::Register(r), v) => Self::Arithmetic(op, w, r, src(v)?),
            Instruction::Multiply(w, r, a, b) => Self::Product(w, r, src(a)?, src(b)?),
            Instruction::Branch(cc, displacement) => Self::Branch { cc: Some(cc), displacement },
            Instruction::Jump(displacement) => Self::Branch { cc: None, displacement },
            _ => return None,
        })
    }

    /// All operands, including destinations. A missing read here would
    /// allow a projected or independent register to escape its domain.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn registers(self) -> u16 {
        let bit = |r: Register| 1u16 << r.index;
        let from = |v| if let RegisterValue::Register(r) = v { bit(r) } else { 0 };
        match self {
            Self::Arithmetic(_, _, r, v) | Self::Move(_, r, v) => bit(r) | from(v),
            Self::Product(_, r, a, b) => bit(r) | from(a) | from(b),
            Self::Address(_, r, a) => bit(r) | a.base.map_or(0, |i| 1 << i) | a.index.map_or(0, |i| 1 << i),
            Self::Jump(r) => bit(r),
            Self::Nop | Self::Carry(_) | Self::Branch { .. } => 0,
        }
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn written_arithmetic_flags(self) -> u64 {
        match self {
            Self::Carry(_) => CF,
            Self::Nop | Self::Jump(_) | Self::Address(..) | Self::Move(..) | Self::Branch { .. } => 0,
            Self::Arithmetic(op, ..) => arithmetic_flags_written(op),
            Self::Product(..) => PRODUCT_FLAGS,
        }
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn repeatable(self) -> bool {
        matches!(self, Self::Arithmetic(..) | Self::Move(..) | Self::Nop | Self::Carry(_))
    }

    /// Materialize the operands for the last real operation of a verified run.
    /// No intermediate register state or flags are visible within this grant.
    fn advance_alu(cpu: &mut Cpu, op: Alu, w: Width, dst: Register, src: RegisterValue, count: u32) {
        // CMP/TEST never write either operand. AND/OR are idempotent, and
        // their flags depend only on the final result.
        if matches!(op, Alu::Compare | Alu::Test | Alu::And | Alu::Or) {
            return;
        }

        let a = cpu.read(dst, w);
        // Both operands were decoded at the same width. Two different slices
        // of the same register can only be its disjoint high and low bytes.
        let same = matches!(src, RegisterValue::Register(r) if r == dst);
        let n = u64::from(count);
        let before = match (op, same) {
            (Alu::Add | Alu::Inc, true) => a.checked_shl(count).unwrap_or(0),
            (Alu::Sub | Alu::Dec | Alu::Xor, true) => 0,
            (Alu::Add | Alu::Inc, false) => a.wrapping_add(src.read(cpu, w).wrapping_mul(n)),
            (Alu::Sub | Alu::Dec, false) => a.wrapping_sub(src.read(cpu, w).wrapping_mul(n)),
            (Alu::Xor, false) => {
                if count & 1 != 0 {
                    a ^ src.read(cpu, w)
                } else {
                    a
                }
            }
            (Alu::Neg, _) => {
                if count & 1 != 0 {
                    a.wrapping_neg()
                } else {
                    a
                }
            }
            (Alu::Not, _) => {
                if count & 1 != 0 {
                    !a
                } else {
                    a
                }
            }
            (Alu::Adc | Alu::Sbb, _) => {
                let source = if same { CarrySource::Destination } else { CarrySource::Invariant(src.read(cpu, w)) };
                let word = CarryWord::read(a, cpu.flags).advance(op, w, source, count);
                cpu.flags = word.flags(cpu.flags);
                word.value
            }
            (Alu::Compare | Alu::Test | Alu::And | Alu::Or, _) => unreachable!(),
        };
        cpu.write(dst, w, before);
    }

    /// One operation or a run with identical bytes. The decoder has
    /// excluded repetitions with changing inputs (e.g. a general LEA).
    #[inline]
    pub(crate) fn apply_run(self, cpu: &mut Cpu, next: u64, count: u32) -> Option<u64> {
        debug_assert!(count > 0);
        if count > 1
            && let Self::Arithmetic(op, w, dst, src) = self
        {
            Self::advance_alu(cpu, op, w, dst, src, count - 1);
        }
        self.apply(cpu, next)
    }

    /// The caller owns the paid PC transition. A taken edge remains
    /// distinguishable from fallthrough even at displacement zero.
    #[inline(always)]
    pub(crate) fn apply(self, cpu: &mut Cpu, next: u64) -> Option<u64> {
        match self {
            Self::Nop => {}
            Self::Carry(on) => cpu.flags = (cpu.flags & !CF) | u64::from(on),
            Self::Jump(r) => return Some(cpu.read(r, Width::Qword)),
            Self::Address(w, dst, mut a) => {
                a.segment = crate::arch::x86::decode::Segment::Flat;
                cpu.write(dst, w, cpu.address_with_stack(a, next, None));
            }
            Self::Move(w, dst, value) => cpu.write(dst, w, value.read(cpu, w)),
            Self::Arithmetic(op, w, dst, src) => {
                let a = cpu.read(dst, w);
                let b = src.read(cpu, w);
                let result = cpu.arithmetic(op, w, a, b);
                if writes_destination(op) {
                    cpu.write(dst, w, result);
                }
            }
            Self::Product(w, dst, a, b) => cpu.write_signed_product(dst, w, a.read(cpu, w), b.read(cpu, w)),
            Self::Branch { cc: Some(cc), displacement } => return cpu.conditional_destination(cc, next, displacement),
            Self::Branch { cc: None, displacement } => return Some(Cpu::branch_destination(next, displacement)),
        }
        None
    }
}
