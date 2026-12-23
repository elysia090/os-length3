//! A read-only word sum with a pointer advance and a DEC/JNZ latch.
use crate::{
    compiler::region::{Operation, Target},
    cpu::decode::{Alu, Instruction, Operand, Register, Width},
};
use super::{word_advance, word_countdown, word_load};
#[cfg(target_arch = "wasm32")]
use crate::{compiler::region::{Exit, ExitKind}, execution::instruction_rules::Rule};

#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) enum Step {
    Accumulate,
    Advance { writes_flags: bool },
}

#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) struct WordFold {
    pub(crate) pointer: u8,
    pub(crate) loaded: u8,
    pub(crate) sum: u8,
    pub(crate) counter: u8,
    pub(crate) width: Width,
    pub(crate) offsets: [u8; 6],
    pub(crate) steps: [Step; 2],
}

fn accumulator(op: &Operation, loaded: Register) -> Option<Register> {
    match op.rule.instruction {
        Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(dst), Operand::Register(src))
            if src == loaded && !dst.high => Some(dst),
        _ => None,
    }
}

fn advance(op: &Operation, pointer: u8) -> Option<Step> {
    let (register, writes_flags) = word_advance(op.rule.instruction)?;
    (register == pointer).then_some(Step::Advance { writes_flags })
}

impl WordFold {
    // Discover one straight operation sequence with optional owner evidence.
    // The same shape proof selects the emitted kernel for every caller.
    #[cfg(target_arch = "wasm32")]
    fn scan<T>(entry: u64, mut lookup: impl FnMut(u64) -> Option<(Rule, T)>) -> Option<([Operation; 5], [T; 5])> {
        let mut pc = entry;
        let mut index = 0u32;
        let mut next = || {
            let (rule, authority) = lookup(pc)?;
            let after = pc.checked_add(u64::from(rule.length))?;
            let target = Target::Inside(if index == 4 { 0 } else { index + 1 });
            let fallthrough = if index == 4 {
                Target::Outside(Exit { pc: after, kind: ExitKind::Cold })
            } else {
                target
            };
            let op = Operation { pc, rule, taken: target, fallthrough };
            pc = after;
            index += 1;
            Some((op, authority))
        };
        let [(a, va), (b, vb), (c, vc), (d, vd), (e, ve)] = [next()?, next()?, next()?, next()?, next()?];
        Some(([a, b, c, d, e], [va, vb, vc, vd, ve]))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn at_reached_pc(
        entry: u64, lookup: impl FnMut(u64) -> Option<(Rule, crate::memory::index::SpanHandle)>,
    ) -> Option<crate::compiler::region::Plan> {
        let (ops, deps) = Self::scan(entry, lookup)?;
        Self::recognize(&ops)?;
        Some(crate::compiler::region::Plan {
            entry, operations: ops.into(), dependencies: deps.into(), handoffs: 0,
        })
    }

    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let [load, first, second, dec, branch] = ops.get(..5)? else { return None };
        let (loaded, pointer) = word_load(load.rule.instruction)?;
        let (counter, width, displacement) = word_countdown(dec.rule.instruction, branch.rule.instruction)?;
        // Both effects follow the load and only interact through flags.
        // Keep their actual order so a cut can expose either intermediate.
        let (sum, steps) = if let Some(sum) = accumulator(first, loaded) {
            (sum, [Step::Accumulate, advance(second, pointer)?])
        } else {
            (accumulator(second, loaded)?, [advance(first, pointer)?, Step::Accumulate])
        };
        let mut seen = 0u16;
        for index in [pointer, loaded.index, sum.index, counter] {
            let bit = 1u16.checked_shl(u32::from(index))?;
            if seen & bit != 0 { return None; }
            seen |= bit;
        }

        let mut offsets = [0u8; 6];
        for (i, op) in ops[..5].iter().enumerate() {
            if load.pc.checked_add(u64::from(offsets[i]))? != op.pc
                || !(1..=15).contains(&op.rule.length)
            {
                return None;
            }
            offsets[i + 1] = offsets[i].checked_add(op.rule.length)?;
            if i < 4 && !matches!(op.taken, Target::Inside(j) if j == i as u32 + 1) {
                return None;
            }
        }
        let fallthrough = load.pc.checked_add(u64::from(offsets[5]))?;
        if !matches!(branch.taken, Target::Inside(0))
            || fallthrough.wrapping_add(displacement as u64) != load.pc
            || match branch.fallthrough {
                Target::Inside(i) => ops.get(i as usize)?.pc != fallthrough,
                Target::Outside(exit) => exit.pc != fallthrough,
            }
        {
            return None;
        }
        // A generic version of the same Plan must not depend on the stack
        // import for a different operation further past this loop.
        if ops[5..].iter().any(|o| matches!(o.rule.instruction, Instruction::Push(..) | Instruction::Pop(..))) {
            return None;
        }
        Some(Self { pointer, loaded: loaded.index, sum: sum.index, counter, width, offsets, steps })
    }
}
