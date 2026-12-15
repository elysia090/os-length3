//! Exact owner-local binary64 register operation, DEC, JNZ. The arithmetic
//! backend may batch a proven exact prefix, but never reassociates rounding.
use crate::{region::{Operation, Target}, x86::{Alu, Instruction, Operand, Width}};

#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) struct ScalarCountdown {
    pub(crate) op: u8,
    pub(crate) dst: u8,
    pub(crate) source: u8,
    pub(crate) counter: u8,
    pub(crate) width: Width,
    pub(crate) offsets: [u8; 4],
}

pub(crate) fn decode(i: Instruction) -> Option<(u8, u8, u8)> {
    let Instruction::NormalScalarMath(op, dst, Operand::Register(src)) = i else { return None };
    (op <= 3 && dst < 16 && src.index < 16 && !src.high).then_some((op, dst, src.index))
}

impl ScalarCountdown {
    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        let [math, dec, jump] = ops else { return None };
        let (op, dst, source) = decode(math.rule.instruction)?;
        let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword),
            Operand::Register(counter), Operand::Immediate(1)) = dec.rule.instruction else { return None };
        let Instruction::Branch(5, delta) = jump.rule.instruction else { return None };
        let mut offsets = [0u8; 4];
        for (i, instruction) in ops.iter().enumerate() {
            if math.pc.checked_add(u64::from(offsets[i]))? != instruction.pc
                || !(1..=15).contains(&instruction.rule.length)
                || !matches!(instruction.taken, Target::Inside(j) if j == ((i + 1) % 3) as u32)
            {
                return None;
            }
            offsets[i + 1] = offsets[i].checked_add(instruction.rule.length)?;
        }
        let end = math.pc.checked_add(u64::from(offsets[3]))?;
        if end.wrapping_add(delta as u64) != math.pc || counter.high || counter.index >= 16
            || !matches!(jump.fallthrough, Target::Outside(e) if e.pc == end)
        {
            return None;
        }
        Some(Self { op, dst, source, counter: counter.index, width, offsets })
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn remaining_work(self, cpu: &crate::cpu::Cpu) -> u64 {
        (cpu.registers[self.counter as usize] & self.width.mask()).saturating_sub(1).saturating_mul(3)
    }
}
