//! SIMD instructions for observed regions and closed register tapes.
use super::*;
use crate::{jit::region::Operation, arch::x86::decode::{Shift, VectorOp}};

pub(crate) enum OperationKind {
    Packed { dst: u8, src: u8, opcode: u8, swap: bool },
    ShuffleDwords { dst: u8, src: u8, control: u8 },
    MultiplyDwords { dst: u8, src: u8 },
    FromI32 { dst: u8, src: u8 },
    Shift { reg: u8, kind: Shift, width: u8, count: u8 },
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

/// Open regions can use the same SIMD emitter without requiring a
/// closed tape. Extra lane operations never enter the tape evaluator.
pub(super) fn binary(insn: Instruction) -> Option<OperationKind> {
    if let Instruction::VectorShift(kind, width @ (2 | 4 | 8 | 16), reg @ 0..=15, count) = insn {
        return Some(OperationKind::Shift { reg, kind, width, count });
    }
    let Instruction::VectorBinary(op, dst, Operand::Register(src)) = insn else { return None };
    if dst >= 16 || src.index >= 16 || src.high { return None; }
    let opcode = match op {
        VectorOp::MulUnsignedDwords => return Some(OperationKind::MultiplyDwords { dst, src: src.index }),
        VectorOp::Equal(1) => 0x23,
        VectorOp::Equal(2) => 0x2d,
        VectorOp::Equal(4) => 0x37,
        VectorOp::Greater(1) => 0x27,
        VectorOp::Greater(2) => 0x31,
        VectorOp::Greater(4) => 0x3b,
        VectorOp::Add(1) => 0x6e,
        VectorOp::Sub(1) => 0x71,
        VectorOp::Add(2) => 0x8e,
        VectorOp::Sub(2) => 0x91,
        VectorOp::Add(8) => 0xce,
        VectorOp::Sub(8) => 0xd1,
        VectorOp::MinU8 => 0x77,
        VectorOp::MaxU8 => 0x79,
        VectorOp::PackSignedBytes => 0x65,
        VectorOp::PackUnsignedBytes => 0x66,
        VectorOp::PackSignedWords => 0x85,
        _ => return decode(insn),
    };
    Some(OperationKind::Packed { dst, src: src.index, opcode, swap: false })
}

pub(super) fn low_word(b: &mut Bytes, v: u8, w: Width) {
    b.load(offset(v) as u32);
    b.mask(w);
}

pub(super) fn scalar(b: &mut Bytes, instruction: Instruction) {
    use Instruction::{VectorLow, VectorScalar};
    use Operand::Register as Reg;
    if let VectorScalar(false, w, v, Reg(r)) = instruction {
        low_word(b, v, w);
        b.write(r, w);
        return;
    }
    // MOVD/MOVQ into XMM zero all higher bits, including the upper lane.
    // Load before either store when both operands name the same vector.
    b.local(CPU);
    let dst = match instruction {
        VectorLow(into, v, Reg(r)) => {
            let (src, dst) = if into { (r.index, v) } else { (v, r.index) };
            low_word(b, src, Width::Qword);
            dst
        }
        VectorLow(true, dst, Operand::Memory(_)) => { b.local(LOADED); dst }
        VectorScalar(true, w, dst, op) => { b.value(op, w); dst }
        _ => unreachable!("memory destinations use the checked store"),
    };
    b.memarg(0x37, 3, offset(dst) as u32);
    b.local(CPU);
    b.i64(0);
    b.memarg(0x37, 3, offset(dst) as u32 + 8);
}

pub(super) fn unpack(b: &mut Bytes, op: VectorOp, dst: u8, src: u8) {
    let (width, start) = match op {
        VectorOp::UnpackLow(n) => (n, 0),
        VectorOp::UnpackHigh(n) => (n, 8),
        _ => unreachable!(),
    };
    b.local(CPU);
    load_vector(b, dst);
    load_vector(b, src);
    simd(b, 13); // interleave the selected halves using i8x16.shuffle
    for pair in 0..8 / width {
        for base in [start, start + 16] {
            let first = base + pair * width;
            b.0.extend(first..first + width);
        }
    }
    store_vector(b, dst);
}

pub(super) fn mask(b: &mut Bytes, dst: Register, src: u8) {
    load_vector(b, src);
    write_mask(b, dst);
}

fn write_mask(b: &mut Bytes, dst: Register) {
    simd(b, 0x64); // i8x16.bitmask
    b.op(0xad); // i64.extend_i32_u
    b.write(dst, Width::Dword);
}

pub(super) fn byte_swap(b: &mut Bytes, w: Width, r: Register) {
    b.local(REGS + u32::from(r.index));
    simd(b, 0x12); // i64x2.splat
    b.i64(0);
    simd(b, 0x12);
    simd(b, 13); // reverse bytes within the low lane
    let bytes = w.bits() as u8 / 8;
    b.0.extend((0..bytes).rev());
    b.0.extend((bytes..16).map(|_| 16));
    simd(b, 0x1d); // i64x2.extract_lane
    b.byte(0);
    b.write(r, w);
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

pub(super) fn offset(reg: u8) -> u64 {
    core::mem::offset_of!(crate::arch::x86::Cpu, vectors) as u64 + 16 * u64::from(reg)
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

fn zero_vector(b: &mut Bytes) {
    simd(b, 12); // v128.const
    b.0.extend([0; 16]);
}

pub(super) fn store_vector(b: &mut Bytes, reg: u8) {
    simd(b, 11); // v128.store
    b.u(0);
    b.u(offset(reg));
}

pub(super) fn copy(b: &mut Bytes, dst: u8, src: u8) {
    if dst != src {
        b.local(CPU);
        load_vector(b, src);
        store_vector(b, dst);
    }
}

pub(super) fn shuffle(b: &mut Bytes, control: u8) {
    simd(b, 13); // i8x16.shuffle
    for lane in 0..4 {
        let first = ((control >> (lane * 2)) & 3) * 4;
        b.0.extend_from_slice(&[first, first + 1, first + 2, first + 3]);
    }
}

/// Register-only packed arithmetic cannot fault. Within a funded block
/// keep intermediate destinations local, then publish each XMM once.
/// No local survives the run, including across a second entry or a call.
pub(super) fn packed_run(b: &mut Bytes, plan: &Plan, ops: &[usize]) -> Option<usize> {
    let ins = |i: usize| plan.operations[i].rule.instruction;
    if !matches!(ins(*ops.first()?), Instruction::VectorBinary(..)) { return None; }
    let n = ops.iter().take_while(|&&i| matches!(binary(ins(i)), Some(OperationKind::Packed { .. }))).count();
    let mask = ops.get(n).and_then(|&i| match ins(i) {
        Instruction::VectorMask(dst, src) => Some((dst, src)),
        _ => None,
    });
    if n == 0 || n == 1 && mask.is_none() { return None; }
    let first = LAST + 1 + b.1.extra.0;
    let mut locals = [None; 16];
    let mut count = 0;
    let get = |b: &mut Bytes, r: u8, locals: &[Option<u32>; 16]| {
        if let Some(local) = locals[r as usize] { b.local(local); }
        else { load_vector(b, r); }
    };
    for &i in &ops[..n] {
        let Some(OperationKind::Packed { dst, src, opcode, swap }) = binary(ins(i)) else { unreachable!() };
        packed(b, dst, src, opcode, swap, |b, r| get(b, r, &locals));
        let slot = locals[dst as usize].get_or_insert_with(|| {
            count += 1;
            first + u32::from(count - 1)
        });
        b.set(*slot);
    }
    if let Some((dst, src)) = mask {
        get(b, src, &locals);
        write_mask(b, dst);
    }
    for (r, local) in locals.into_iter().enumerate() {
        if let Some(slot) = local {
            b.local(CPU);
            b.local(slot);
            store_vector(b, r as u8);
        }
    }
    b.1.vectors = b.1.vectors.max(count);
    Some(n + usize::from(mask.is_some()))
}

fn packed(b: &mut Bytes, dst: u8, src: u8, opcode: u8, swap: bool, get: impl Fn(&mut Bytes, u8)) {
    if opcode == 0x51 && dst == src {
        zero_vector(b);
    } else {
        let (a, z) = if swap { (src, dst) } else { (dst, src) };
        get(b, a);
        get(b, z);
        simd(b, opcode);
    }
}

impl OperationKind {
    /// An exact single-instruction cut, publishing only the destination.
    pub(super) fn emit(self, b: &mut Bytes) {
        b.local(CPU);
        match self {
            Self::Packed { dst, src, opcode, swap } => {
                packed(b, dst, src, opcode, swap, load_vector);
                store_vector(b, dst);
            }
            Self::ShuffleDwords { dst, src, control } => {
                load_vector(b, src);
                load_vector(b, src);
                shuffle(b, control);
                store_vector(b, dst);
            }
            Self::MultiplyDwords { dst, src } => {
                // The even doublewords, side by side for the widening product.
                for r in [dst, src] {
                    load_vector(b, r);
                    load_vector(b, r);
                    shuffle(b, 0x08);
                }
                simd(b, 0xde); // i64x2.extmul_low_i32x4_u
                store_vector(b, dst);
            }
            Self::Shift { reg, kind, width, count } => {
                let bits = 8 * u32::from(width);
                let count = u32::from(count);
                if width == 16 {
                    // PSLLDQ and PSRLDQ move whole bytes; lanes past the end
                    // come from a zero vector, as in an x86 count above 15.
                    let by = count.min(16) as u8;
                    load_vector(b, reg);
                    zero_vector(b);
                    simd(b, 13); // i8x16.shuffle
                    for i in 0..16u8 {
                        b.byte(match kind {
                            Shift::Left => if i < by { 16 } else { i - by },
                            _ => if i + by < 16 { i + by } else { 16 },
                        });
                    }
                } else if kind != Shift::Arithmetic && count >= bits {
                    // Wasm takes the count modulo the lane width; x86 clears.
                    zero_vector(b);
                } else {
                    load_vector(b, reg);
                    b.i32(count.min(bits - 1) as i32);
                    let base = match width { 2 => 0x8b, 4 => 0xab, _ => 0xcb };
                    simd(b, base + match kind { Shift::Left => 0, Shift::Arithmetic => 1, _ => 2 });
                }
                store_vector(b, reg);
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
