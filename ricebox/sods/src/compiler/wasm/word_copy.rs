//! Counted forward Qword transfers with two explicit pointer updates.
//! The recognized loop has no host calls or hidden address components.
use crate::{
    region::{ExitKind, Operation, Target},
    x86::{Address, Alu, Instruction, Operand, Register, Width},
};

/// The three effects between the load and DEC, in actual guest order.
#[derive(Clone, Copy)]
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub(crate) enum Transfer {
    Store,
    Advance { register: u8, writes_flags: bool },
}

#[derive(Clone, Copy)]
#[cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]
pub(crate) struct WordCopy {
    pub source: u8,
    pub destination: u8,
    pub scratch: u8,
    pub transfer: [Transfer; 3],
    pub counter: u8,
    pub width: Width,
    pub offsets: [u8; 7],
}

fn pointer(a: Address, displacement: i32) -> Option<u8> {
    (a.index.is_none() && a.displacement == displacement && !a.rip && !a.narrow && !a.fs)
        .then_some(a.base?)
}

// A pointer may advance exactly once, and only after its address has
// been consumed. The load has already consumed the source; the destination
// is not eligible until the store. The two advances need not be adjacent.
fn schedule(source: u8, scratch: Register, ops: [&Operation; 3]) -> Option<(u8, [Transfer; 3])> {
    let mut transfer = [Transfer::Store; 3];
    let mut destination = None;
    let mut updated = 0u16;
    for (step, op) in transfer.iter_mut().zip(ops) {
        let (r, writes_flags) = match op.rule.instruction {
            Instruction::Mov(Width::Qword, Operand::Memory(write), Operand::Register(value))
                if destination.is_none() && value == scratch => {
                    destination = Some(pointer(write, 0)?);
                    continue;
                }
            Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(r), Operand::Immediate(8)) =>
                (r, true),
            Instruction::Lea(Width::Qword, r, a) if pointer(a, 8)? == r.index => (r, false),
            _ => return None,
        };
        let bit = 1u16.checked_shl(u32::from(r.index))?;
        if r.high || updated & bit != 0 || (r.index != source && Some(r.index) != destination) {
            return None;
        }
        updated |= bit;
        *step = Transfer::Advance { register: r.index, writes_flags };
    }
    Some((destination?, transfer))
}

impl WordCopy {
    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let [load, a, b, c, dec, branch] = ops else { return None };
        let Instruction::Mov(Width::Qword, Operand::Register(tmp), Operand::Memory(read)) =
            load.rule.instruction else { return None };
        let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword),
            Operand::Register(count), Operand::Immediate(1)) = dec.rule.instruction else { return None };
        let Instruction::Branch(5, displacement) = branch.rule.instruction else { return None };
        let source = pointer(read, 0)?;
        let (destination, transfer) = schedule(source, tmp, [a, b, c])?;
        if tmp.high || count.high {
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
            source, destination, scratch: tmp.index, transfer,
            counter: count.index, width, offsets,
        })
    }
}
