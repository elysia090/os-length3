//! Counted forward Qword transfers with two explicit pointer updates.
//! The recognized loop has no host calls or hidden address components.
use crate::{
    region::{ExitKind, Operation, Target},
    x86::{Address, Alu, Instruction, Operand, Width},
};

#[derive(Clone, Copy)]
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub(crate) struct WordCopy {
    pub source: u8,
    pub destination: u8,
    pub scratch: u8,
    pub updates: [u8; 2],
    pub counter: u8,
    pub width: Width,
    pub offsets: [u8; 7],
}

fn pointer(a: Address) -> Option<u8> {
    (a.index.is_none() && a.displacement == 0 && !a.rip && !a.narrow && !a.fs)
        .then_some(a.base?)
}

fn advance(op: &Operation) -> Option<u8> {
    match op.rule.instruction {
        Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(r), Operand::Immediate(8))
            if !r.high => Some(r.index),
        _ => None,
    }
}

impl WordCopy {
    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let [load, store, first, second, dec, branch] = ops else { return None };
        let Instruction::Mov(Width::Qword, Operand::Register(tmp), Operand::Memory(read)) =
            load.rule.instruction else { return None };
        let Instruction::Mov(Width::Qword, Operand::Memory(write), Operand::Register(value)) =
            store.rule.instruction else { return None };
        let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword),
            Operand::Register(count), Operand::Immediate(1)) = dec.rule.instruction else { return None };
        let Instruction::Branch(5, displacement) = branch.rule.instruction else { return None };
        let source = pointer(read)?;
        let destination = pointer(write)?;
        let updates = [advance(first)?, advance(second)?];
        if tmp.high || count.high || tmp != value
            || (updates != [source, destination] && updates != [destination, source])
        {
            return None;
        }
        let mut seen = 0u16;
        for reg in [source, destination, tmp.index, count.index] {
            if reg >= 16 || seen & (1 << reg) != 0 {
                return None;
            }
            seen |= 1 << reg;
        }

        let mut offsets = [0u8; 7];
        for (i, op) in ops.iter().enumerate() {
            if load.pc.checked_add(u64::from(offsets[i]))? != op.pc
                || !(1..=15).contains(&op.rule.length)
            {
                return None;
            }
            offsets[i + 1] = offsets[i].checked_add(op.rule.length)?;
            if i < 5 && ![op.taken, op.fallthrough].iter()
                .all(|t| matches!(t, Target::Inside(j) if *j as usize == i + 1))
            {
                return None;
            }
        }
        let end = load.pc.checked_add(u64::from(offsets[6]))?;
        if end.wrapping_add(displacement as u64) != load.pc
            || !matches!(branch.taken, Target::Inside(0))
            || !matches!(branch.fallthrough, Target::Outside(e)
                if e.pc == end && matches!(e.kind, ExitKind::Cold | ExitKind::Handoff))
        {
            return None;
        }
        Some(Self {
            source, destination, scratch: tmp.index, updates,
            counter: count.index, width, offsets,
        })
    }
}
