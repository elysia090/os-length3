//! Closed register countdowns. The ordinary Plan authorizes the body and
//! the typed tape owns the exact budget cuts for FP and packed operations.
mod wasm;

use crate::{
    region::{ExitKind, Operation, Target},
    tier::xmm_loop,
    x86::{Alu, Instruction, Operand, Width},
};

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Nop,
    Float { op: u8, dst: u8, src: u8 },
    Packed { dst: u8, src: u8, opcode: u8, swap: bool },
    Shuffle { dst: u8, src: u8, control: u8 },
    FromI32 { dst: u8, src: u8 },
}
impl Step {
    pub(crate) fn decode_scalar(insn: Instruction) -> Option<Self> {
        let Instruction::NormalScalarMath(op, dst, Operand::Register(src)) = insn else { return None };
        (op <= 3 && dst < 16 && src.index < 16 && !src.high)
            .then_some(Self::Float { op, dst, src: src.index })
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn decode(insn: Instruction) -> Option<Self> {
        if matches!(insn, Instruction::Nop) {
            return Some(Self::Nop);
        }
        if let Some(step) = Self::decode_scalar(insn) {
            return Some(step);
        }
        match xmm_loop::decode(insn)? {
            xmm_loop::OperationKind::Packed { dst, src, opcode, swap } =>
                Some(Self::Packed { dst, src, opcode, swap }),
            xmm_loop::OperationKind::ShuffleDwords { dst, src, control } =>
                Some(Self::Shuffle { dst, src, control }),
            xmm_loop::OperationKind::FromI32 { dst, src } =>
                Some(Self::FromI32 { dst, src }),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Shape {
    pub(crate) counter: u8,
    pub(crate) width: Width,
    pub(crate) live: u16,
    pub(crate) written: u16,
    pub(crate) exit: u64,
    pub(crate) floating: bool,
    // Padding still owns an ordinal, but does not consume a data operation.
    pub(crate) single_float: Option<usize>,
}
impl Shape {
    #[cold]
    #[inline(never)]
    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let (branch, before) = ops.split_last()?;
        let (dec, body) = before.split_last()?;
        if body.is_empty() || ops.len() > crate::runtime::Engine::SPAN_CAPACITY {
            return None;
        }
        let Instruction::Branch(5, disp) = branch.rule.instruction else { return None };
        let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword),
            Operand::Register(counter), Operand::Immediate(1)) = dec.rule.instruction else { return None };
        let mut floating = false;
        let (mut live, mut written) = (0u16, 0u16);
        let mut single_float = None;
        for (i, op) in body.iter().enumerate() {
            let dst = match Step::decode(op.rule.instruction)? {
                Step::Nop => continue,
                Step::Float { dst, src, .. } => { floating = true; live |= 1 << src; dst }
                Step::Packed { dst, src, .. } | Step::Shuffle { dst, src, .. } => {
                    live |= 1 << src;
                    dst
                }
                Step::FromI32 { dst, .. } => dst
            };
            single_float = (written == 0 && floating).then_some(i);
            live |= 1 << dst;
            written |= 1 << dst;
        }
        if written == 0 { return None; }
        for (i, op) in before.iter().enumerate() {
            let len = op.rule.length;
            if !(1..=15).contains(&len)
                || op.pc.checked_add(u64::from(len))? != ops[i + 1].pc
                || !matches!(op.taken, Target::Inside(j) if j as usize == i + 1)
            {
                return None;
            }
        }
        if !(1..=15).contains(&branch.rule.length) { return None; }
        let exit = branch.pc.checked_add(u64::from(branch.rule.length))?;
        if counter.high || counter.index >= 16
            || exit.wrapping_add(disp as u64) != body[0].pc
            || !matches!(branch.taken, Target::Inside(0))
            || !matches!(branch.fallthrough, Target::Outside(e)
                if e.pc == exit && ((floating && body.len() == 1) || e.kind == ExitKind::Cold))
        {
            return None;
        }
        Some(Self { counter:counter.index, width, live, written, exit, floating, single_float })
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn remaining_work(self, plan: &crate::region::Plan, cpu: &crate::cpu::Cpu) -> u64 {
        (cpu.registers[self.counter as usize] & self.width.mask())
            .saturating_sub(1).saturating_mul(plan.operations.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{region::Exit, rule::Rule, x86::Register};

    fn loop_with(body: usize, kind: ExitKind) -> Vec<Operation> {
        let reg = Register { index: 1, high: false };
        let n = body + 2;
        (0..n).map(|i| {
            let instruction = if i < body {
                Instruction::NormalScalarMath(1, 0, Operand::Register(reg))
            } else if i == body {
                Instruction::Alu(Alu::Dec, Width::Dword, Operand::Register(reg), Operand::Immediate(1))
            } else {
                Instruction::Branch(5, -(n as i64))
            };
            let inside = Target::Inside(((i+1)%n) as u32);
            let exit = Target::Outside(Exit { pc:n as u64,kind });
            Operation { pc:i as u64, rule:Rule::new(instruction,1), taken:inside,
                        fallthrough:if i+1==n {exit} else {inside} }
        }).collect()
    }

    #[test]
    fn scalar_exit_retains_the_old_domain_without_widening_mixed_plans() {
        for kind in [ExitKind::Cold,ExitKind::Handoff,ExitKind::SideEffect,ExitKind::ReadGuard,ExitKind::Budget] {
            assert!(Shape::recognize(&loop_with(1,kind)).is_some());
            assert_eq!(Shape::recognize(&loop_with(2,kind)).is_some(),kind==ExitKind::Cold);
        }
        let mut ops=loop_with(1,ExitKind::Cold);
        let last = ops.last_mut().unwrap();
        last.fallthrough = Target::Outside(Exit {pc:4,kind:ExitKind::Cold});
        assert!(Shape::recognize(&ops).is_none());
    }
}
