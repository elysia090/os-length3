//! Counted forward Qword transfers with two explicit pointer updates.
//! The recognized loop has no host calls or hidden address components.
use crate::{
    jit::region::{ExitKind, Operation, Target},
    arch::x86::decode::{Instruction, Operand, Register, Width},
};
use super::{word_advance, word_base, word_countdown, word_load};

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

// A pointer may advance exactly once, and only after its address has
// been consumed. The load has already consumed the source; the destination
// is not eligible until the store. The two advances need not be adjacent.
fn schedule(source: u8, scratch: Register, ops: [&Operation; 3]) -> Option<(u8, [Transfer; 3])> {
    let mut transfer = [Transfer::Store; 3];
    let mut destination = None;
    let mut updated = 0u16;
    for (step, op) in transfer.iter_mut().zip(ops) {
        if let Instruction::Mov(Width::Qword, Operand::Memory(write), Operand::Register(value)) = op.rule.instruction
            && destination.is_none() && value == scratch
        {
            destination = Some(word_base(write, 0)?);
            continue;
        }
        let (register, writes_flags) = word_advance(op.rule.instruction)?;
        let bit = 1u16.checked_shl(u32::from(register))?;
        if updated & bit != 0 || (register != source && Some(register) != destination) {
            return None;
        }
        updated |= bit;
        *step = Transfer::Advance { register, writes_flags };
    }
    Some((destination?, transfer))
}

impl WordCopy {
    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let [load, a, b, c, dec, branch] = ops else { return None };
        let (tmp, source) = word_load(load.rule.instruction)?;
        let (counter, width, displacement) = word_countdown(dec.rule.instruction, branch.rule.instruction)?;
        let (destination, transfer) = schedule(source, tmp, [a, b, c])?;
        let mut seen = 0u16;
        for reg in [source, destination, tmp.index, counter] {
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
            counter, width, offsets,
        })
    }
}
