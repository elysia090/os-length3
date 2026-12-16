//! Owner-private XMM operations: dword arithmetic, Boolean operations,
//! shuffles, and exact i32-to-binary64 conversion.
use super::*;
use crate::{region::Operation, x86::VectorOp};

pub(crate) enum OperationKind {
    Packed { dst: u8, src: u8, opcode: u8, swap: bool },
    ShuffleDwords { dst: u8, src: u8, control: u8 },
    FromI32 { dst: u8, src: u8 },
}

pub(crate) fn decode(insn: Instruction) -> Option<OperationKind> {
    match insn {
        Instruction::VectorBinary(op, dst, Operand::Register(src))
            if dst < 16 && src.index < 16 && !src.high =>
        {
            let (opcode, swap) = match op {
                VectorOp::Add(4) => (0xae, false), // i32x4.add
                VectorOp::Sub(4) => (0xb1, false), // i32x4.sub
                VectorOp::And => (0x4e, false),
                // Wasm computes a & !b; x86 computes !dst & src.
                VectorOp::AndNot => (0x4f, true),
                VectorOp::Or => (0x50, false),
                VectorOp::Xor => (0x51, false),
                _ => return None,
            };
            Some(OperationKind::Packed { dst, src: src.index, opcode, swap })
        }
        Instruction::VectorShuffle(0, dst, src, control) if dst < 16 && src < 16 => {
            Some(OperationKind::ShuffleDwords { dst, src, control })
        }
        Instruction::SignedIntToDouble(Width::Dword, dst, Operand::Register(src))
            if dst < 16 && src.index < 16 && !src.high =>
        {
            Some(OperationKind::FromI32 { dst, src: src.index })
        }
        _ => None,
    }
}

pub(crate) fn closed(ops: &[Operation]) -> bool {
    let Some((last, body)) = ops.split_last() else { return false };
    let Some(head) = body.first() else { return false };
    let Instruction::Branch(_, disp) = last.rule.instruction else { return false };
    let exit = last.pc.wrapping_add(u64::from(last.rule.length));
    decode(head.rule.instruction).is_some()
        && exit.wrapping_add(disp as u64) == head.pc
        && matches!(last.taken, Target::Inside(0))
        && matches!(last.fallthrough, Target::Outside(Exit { pc, kind: ExitKind::Cold }) if pc == exit)
        && body.iter().enumerate().all(|(i, op)| {
            let insn = op.rule.instruction;
            (decode(insn).is_some() || register_only(insn))
                && !matches!(insn, Instruction::Branch(..) | Instruction::Jump(_))
                && matches!(op.taken, Target::Inside(n) if n as usize == i + 1)
                && op.pc.wrapping_add(u64::from(op.rule.length)) == ops[i + 1].pc
        })
}

fn offset(reg: u8) -> u64 {
    core::mem::offset_of!(crate::cpu::Cpu, vectors) as u64 + 16 * u64::from(reg)
}

pub(super) fn simd(b: &mut Bytes, op: u8) {
    b.op(0xfd);
    b.u(u64::from(op));
}

fn load_vector(b: &mut Bytes, reg: u8) {
    b.local(CPU);
    simd(b, 0); // v128.load
    b.u(0);
    b.u(offset(reg));
}

fn store_vector(b: &mut Bytes, reg: u8) {
    simd(b, 11); // v128.store
    b.u(0);
    b.u(offset(reg));
}

pub(super) fn shuffle(b: &mut Bytes, control: u8) {
    simd(b, 13); // i8x16.shuffle
    for lane in 0..4 {
        let first = ((control >> (lane * 2)) & 3) * 4;
        b.0.extend_from_slice(&[first, first + 1, first + 2, first + 3]);
    }
}

impl OperationKind {
    /// An exact single-instruction cut, publishing only the destination.
    pub(super) fn emit(self, b: &mut Bytes) {
        b.local(CPU);
        match self {
            Self::Packed { dst, src, opcode, swap } => {
                let (a, z) = if swap { (src, dst) } else { (dst, src) };
                load_vector(b, a);
                load_vector(b, z);
                simd(b, opcode);
                store_vector(b, dst);
            }
            Self::ShuffleDwords { dst, src, control } => {
                load_vector(b, src);
                load_vector(b, src);
                shuffle(b, control);
                store_vector(b, dst);
            }
            Self::FromI32 { dst, src } => {
                // Every signed i32 is exact in f64. A narrow store preserves
                // the upper lane and does not change MXCSR.
                b.local(REGS + u32::from(src));
                b.op(0xa7);
                b.op(0xb7); // f64.convert_i32_s
                b.op(0x39); // f64.store
                b.u(3);
                b.u(offset(dst));
            }
        }
    }
}
