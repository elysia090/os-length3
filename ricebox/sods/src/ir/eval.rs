//! The concrete domain: operations on a `Cpu`.
use super::{Op, writes_destination};
use crate::arch::x86::{
    CF, Cpu,
    carry::{CarrySource, CarryWord},
    decode::{Alu, Operand, Register, Width},
};

/// `word` is the caller's load of a memory source.
#[inline(always)]
pub(crate) fn read(cpu: &Cpu, v: Operand, w: Width, word: u64) -> u64 {
    match v {
        Operand::Register(r) => cpu.read(r, w),
        Operand::Immediate(v) => v & w.mask(),
        Operand::Memory(_) => word,
    }
}

impl Op {
    /// Materialize the operands for the last real operation of a verified run.
    /// No intermediate register state or flags are visible within this grant.
    fn advance_alu(cpu: &mut Cpu, op: Alu, w: Width, dst: Register, src: Operand, count: u32) {
        // CMP/TEST never write either operand. AND/OR are idempotent, and
        // their flags depend only on the final result.
        if matches!(op, Alu::Compare | Alu::Test | Alu::And | Alu::Or) {
            return;
        }

        let a = cpu.read(dst, w);
        // Both operands were decoded at the same width. Two different slices
        // of the same register can only be its disjoint high and low bytes.
        let same = matches!(src, Operand::Register(r) if r == dst);
        let n = u64::from(count);
        let before = match (op, same) {
            (Alu::Add | Alu::Inc, true) => a.checked_shl(count).unwrap_or(0),
            (Alu::Sub | Alu::Dec | Alu::Xor, true) => 0,
            (Alu::Add | Alu::Inc, false) => a.wrapping_add(read(cpu, src, w, 0).wrapping_mul(n)),
            (Alu::Sub | Alu::Dec, false) => a.wrapping_sub(read(cpu, src, w, 0).wrapping_mul(n)),
            (Alu::Xor, false) => {
                if count & 1 != 0 {
                    a ^ read(cpu, src, w, 0)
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
                let source = if same { CarrySource::Destination } else { CarrySource::Invariant(read(cpu, src, w, 0)) };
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
        debug_assert!(self.load().is_none());
        self.apply_with(cpu, next, 0)
    }

    /// The same, with the word that `load` names.
    #[inline(always)]
    pub(crate) fn apply_with(self, cpu: &mut Cpu, next: u64, word: u64) -> Option<u64> {
        match self {
            Self::Nop => {}
            Self::Carry(on) => cpu.flags = (cpu.flags & !CF) | u64::from(on),
            Self::Jump(r) => return Some(cpu.read(r, Width::Qword)),
            Self::Address(w, dst, mut a) => {
                a.segment = crate::arch::x86::decode::Segment::Flat;
                cpu.write(dst, w, cpu.address_with_stack(a, next, None));
            }
            Self::Move(w, dst, value) => cpu.write(dst, w, read(cpu, value, w, word)),
            Self::Arithmetic(op, w, dst, src) => {
                let a = cpu.read(dst, w);
                let b = read(cpu, src, w, word);
                let result = cpu.arithmetic(op, w, a, b);
                if writes_destination(op) {
                    cpu.write(dst, w, result);
                }
            }
            Self::Product(w, dst, a, b) => {
                let (a, b) = (read(cpu, a, w, word), read(cpu, b, w, word));
                cpu.write_signed_product(dst, w, a, b);
            },
            Self::Exchange(w, a, b) => {
                let (x, y) = (cpu.read(a, w), cpu.read(b, w));
                cpu.write(b, w, x);
                cpu.write(a, w, y);
            }
            Self::Extend { width, from, signed, dst, src } => {
                let value = read(cpu, src, from, word);
                let shift = 64 - from.bits();
                let value = if signed { (((value << shift) as i64) >> shift) as u64 } else { value };
                cpu.write(dst, width, value);
            }
            Self::Shift(op, w, r, n) => {
                let (value, flags) = Cpu::shift_result(cpu.flags, op, w, cpu.read(r, w), n.into());
                cpu.write(r, w, value);
                cpu.flags = flags;
            }
            Self::ByteSwap(w, r) => {
                let bytes = cpu.read(r, w).swap_bytes();
                cpu.write(r, w, bytes >> (64 - w.bits()));
            }
            Self::Select(cc, w, r, v) => {
                let value = if cpu.condition(cc) { read(cpu, v, w, word) } else { cpu.read(r, w) };
                cpu.write(r, w, value);
            }
            Self::Set(cc, r) => cpu.write(r, Width::Byte, cpu.condition(cc).into()),
            Self::BitScan(reverse, w, r, v) => {
                let (bit, flags) = Cpu::bit_scan(cpu.flags, reverse, cpu.read(r, w), read(cpu, v, w, word));
                cpu.write(r, w, bit);
                cpu.flags = flags;
            }
            Self::PopCount(w, r, v) => {
                let (count, flags) = Cpu::pop_count(cpu.flags, read(cpu, v, w, word));
                cpu.write(r, w, count);
                cpu.flags = flags;
            }
            Self::Branch { cc: Some(cc), displacement } => return cpu.conditional_destination(cc, next, displacement),
            Self::Branch { cc: None, displacement } => return Some(Cpu::branch_destination(next, displacement)),
        }
        None
    }
}
