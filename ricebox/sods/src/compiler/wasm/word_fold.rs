//! A read-only word sum expressed as MOV, ADD, ADD, DEC, JNZ. Identify
//! registers and actual successors; neither a program name nor its layout
//! selects this kernel.
use crate::{
    region::{Operation, Target},
    x86::{Address, Alu, Instruction, Operand, Width},
};
#[cfg(target_arch = "wasm32")]
use crate::{region::{Exit, ExitKind}, rule::Rule};

#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) struct WordFold {
    pub(crate) pointer: u8,
    pub(crate) loaded: u8,
    pub(crate) sum: u8,
    pub(crate) counter: u8,
    pub(crate) width: Width,
    pub(crate) offsets: [u8; 6],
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
        entry: u64, lookup: impl FnMut(u64) -> Option<(Rule, crate::cache::SpanHandle)>,
    ) -> Option<crate::region::Plan> {
        let (ops, deps) = Self::scan(entry, lookup)?;
        Self::recognize(&ops)?;
        Some(crate::region::Plan {
            entry, operations: ops.into(), dependencies: deps.into(), handoffs: 0,
        })
    }

    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let [load, sum, advance, dec, branch] = ops.get(..5)? else { return None };
        let Instruction::Mov(Width::Qword, Operand::Register(loaded), Operand::Memory(Address {
            base: Some(pointer), index: None, displacement: 0, rip: false, fs: false, narrow: false,
            ..
        })) = load.rule.instruction else { return None };
        let Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(accumulator), Operand::Register(source)) =
            sum.rule.instruction else { return None };
        let Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(cursor), Operand::Immediate(8)) =
            advance.rule.instruction else { return None };
        let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword), Operand::Register(counter), Operand::Immediate(1)) =
            dec.rule.instruction else { return None };
        let Instruction::Branch(5, displacement) = branch.rule.instruction else { return None };
        if source != loaded || cursor.index != pointer || [loaded, accumulator, cursor, counter]
            .iter().any(|r| r.high || r.index >= 16)
        {
            return None;
        }
        let distinct = [pointer, loaded.index, accumulator.index, counter.index]
            .into_iter().fold(0u16, |mask, r| mask | (1u16 << r));
        if distinct.count_ones() != 4 {
            return None;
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
        Some(Self { pointer, loaded: loaded.index, sum: accumulator.index, counter: counter.index, width, offsets })
    }
}
