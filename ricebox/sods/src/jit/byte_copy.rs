//! Six decoded instructions implement a byte-copy-until-zero loop. Recognize
//! semantics and exact CFG edges, never a binary name, absolute PC or encoding.
use crate::{
    jit::region::{Operation, Target},
    arch::x86::decode::{Alu, Instruction, Operand, Width},
};
#[derive(Clone, Copy)]
pub(crate) struct ByteCopy {
    pub(crate) source: u8,
    pub(crate) destination: u8,
    pub(crate) byte: u8,
    // Relative PC offsets of the six instructions and the genuine fallthrough.
    pub(crate) offsets: [u8; 7],
}
impl ByteCopy {
    pub(crate) fn from_operations(ops: &[Operation]) -> Option<Self> {
        let [s, d, l, w, t, j] = ops else { return None };
        let inc = |op: &Operation| match op.rule.instruction {
            Instruction::Alu(
                Alu::Add,
                Width::Qword,
                Operand::Register(r),
                Operand::Immediate(1),
            ) if !r.high => Some(r.index),
            _ => None,
        };
        let (source, destination) = (inc(s)?, inc(d)?);
        let ptr = |a: crate::arch::x86::decode::Address, reg: u8| {
            a.base == Some(reg)
                && a.index.is_none()
                && !a.rip
                && a.segment == crate::arch::x86::decode::Segment::Flat
                && !a.narrow
                && a.displacement == 0
        };
        let Instruction::Extend(Width::Dword, Width::Byte, false, b, Operand::Memory(a)) =
            l.rule.instruction
        else {
            return None;
        };
        if b.high
            || !ptr(a, source)
            || source == destination
            || source == b.index
            || destination == b.index
        {
            return None;
        }
        let Instruction::Mov(Width::Byte, Operand::Memory(a), Operand::Register(v)) =
            w.rule.instruction
        else {
            return None;
        };
        if v != b
            || !ptr(a, destination)
            || t.rule.instruction
                != Instruction::Alu(
                    Alu::Test,
                    Width::Byte,
                    Operand::Register(b),
                    Operand::Register(b),
                )
        {
            return None;
        }
        let Instruction::Branch(5, disp) = j.rule.instruction else {
            return None;
        };
        let mut offsets = [0u8; 7];
        for (i, o) in ops.iter().enumerate() {
            if o.pc != s.pc.checked_add(u64::from(offsets[i]))?
                || !(1..=15).contains(&o.rule.length)
            {
                return None;
            }
            offsets[i + 1] = offsets[i].checked_add(o.rule.length)?;
            if i < 5
                && (!matches!(o.taken,Target::Inside(n) if n==i as u32+1)
                    || !matches!(o.fallthrough,Target::Inside(n) if n==i as u32+1))
            {
                return None;
            }
        }
        let end = s.pc.checked_add(u64::from(offsets[6]))?;
        if end.wrapping_add(disp as u64) != s.pc
            || !matches!(j.taken, Target::Inside(0))
            || !matches!(j.fallthrough,Target::Outside(e) if e.pc==end)
        {
            return None;
        }
        Some(Self {
            source,
            destination,
            byte: b.index,
            offsets,
        })
    }
}
