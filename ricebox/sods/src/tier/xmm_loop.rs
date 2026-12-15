//! Owner-private XMM loops: dword arithmetic, bitwise operations, shuffles and
//! exact i32-to-binary64 conversion. No guest memory or host calls in the body.
use super::*;
use crate::{region::Operation, x86::VectorOp};

const FIRST_VECTOR: u32 = LAST + 1;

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

pub(crate) struct XmmCountdown<'a> {
    payload: &'a [Operation],
    dec: &'a Operation,
    branch: &'a Operation,
    counter: u32,
    width: Width,
    live: u16,
    written: u16,
}

impl<'a> XmmCountdown<'a> {
    /// The owner has already checked adjacency, the sole backedge and cold exit.
    pub(crate) fn recognize(ops: &'a [Operation]) -> Option<Self> {
        let (branch, body) = ops.split_last()?;
        let (dec, payload) = body.split_last()?;
        let Instruction::Branch(5, _) = branch.rule.instruction else { return None };
        let Instruction::Alu(
            Alu::Dec, width @ (Width::Dword | Width::Qword),
            Operand::Register(reg), Operand::Immediate(1),
        ) = dec.rule.instruction else { return None };
        if reg.high || reg.index >= 16 || payload.is_empty() {
            return None;
        }
        let mut live = 0u16;
        let mut written = 0u16;
        for op in payload {
            let dst = match decode(op.rule.instruction)? {
                OperationKind::Packed { dst, src, .. }
                | OperationKind::ShuffleDwords { dst, src, .. } => {
                    live |= 1 << src;
                    dst
                }
                OperationKind::FromI32 { dst, .. } => dst,
            };
            live |= 1 << dst;
            written |= 1 << dst;
        }
        Some(Self { payload, dec, branch, counter: REGS + u32::from(reg.index), width, live, written })
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn remaining_work(&self, cpu: &crate::cpu::Cpu) -> u64 {
        let count = cpu.registers[(self.counter - REGS) as usize] & self.width.mask();
        count.saturating_sub(1).saturating_mul(self.payload.len() as u64 + 2)
    }

    pub(super) fn locals(&self) -> u32 {
        self.live.count_ones()
    }

    pub(super) fn vector(&self, reg: u8) -> u32 {
        FIRST_VECTOR + (self.live & ((1 << reg) - 1)).count_ones()
    }

    fn emit_payload(&self, b: &mut Bytes) {
        for reg in 0..16 {
            if self.live & (1 << reg) != 0 {
                load_vector(b, reg);
                b.set(self.vector(reg));
            }
        }

        // This memory-free plan no longer needs its cursor scratch pointer.
        b.local(LOADED);
        b.op(0xa7);
        if let Some((prefix, period)) = super::xmm_bitlap::Lap::orbit(self.payload) {
            // LOADED remains the full logical budget. Once the state has
            // joined its proven orbit, any whole periods are unobservable.
            if period == 1 {
                b.i32(prefix);
                b.local(LOADED);
                b.op(0xa7);
                b.i32(prefix);
                b.op(0x49); // i32.lt_u
                b.op(0x1b);
            } else {
                b.op(0x22);
                b.u(SCRATCH.into());
                b.i32(prefix);
                b.op(0x4f); // i32.ge_u
                b.op(0x04);
                b.byte(0x7f); // if (result i32)
                b.local(SCRATCH);
                b.i32(prefix);
                b.op(0x6b);
                b.i32(period);
                b.op(0x70); // i32.rem_u
                b.i32(prefix);
                b.op(0x6a);
                b.op(0x05);
                b.local(SCRATCH);
                b.op(0x0b);
            }
        }
        b.set(SCRATCH);
        b.op(0x03);
        b.byte(0x40);
        if let Some(folded) = super::xmm_bitlap::Lap::recognize(self.payload) {
            folded.emit(b, self);
        } else {
            for op in self.payload {
                match decode(op.rule.instruction).unwrap() {
                    OperationKind::Packed { dst, src, opcode, swap } => {
                        let (a, z) = if swap { (src, dst) } else { (dst, src) };
                        b.local(self.vector(a));
                        b.local(self.vector(z));
                        simd(b, opcode);
                        b.set(self.vector(dst));
                    }
                    OperationKind::ShuffleDwords { dst, src, control } => {
                        b.local(self.vector(src));
                        b.local(self.vector(src));
                        shuffle(b, control);
                        b.set(self.vector(dst));
                    }
                    OperationKind::FromI32 { dst, src } => {
                        b.local(self.vector(dst));
                        let reg = REGS + u32::from(src);
                        b.local(reg);
                        b.op(0xa7);
                        if reg == self.counter {
                            // Reconstruct the pre-DEC value for this lap.
                            b.local(LOADED);
                            b.op(0xa7);
                            b.op(0x6b);
                            b.local(SCRATCH);
                            b.op(0x6a);
                        }
                        b.op(0xb7); // f64.convert_i32_s
                        simd(b, 0x22); // f64x2.replace_lane
                        b.byte(0);
                        b.set(self.vector(dst));
                    }
                }
            }
        }
        b.local(SCRATCH);
        b.i32(1);
        b.op(0x6b);
        b.op(0x22);
        b.u(SCRATCH.into());
        b.op(0x0d);
        b.u(0);
        b.op(0x0b);

        for reg in 0..16 {
            if self.written & (1 << reg) != 0 {
                b.local(CPU);
                b.local(self.vector(reg));
                store_vector(b, reg);
            }
        }
    }

    pub(super) fn emit(&self, b: &mut Bytes, cursor: bool) {
        let n = self.payload.len() as i32 + 2;
        let entry = self.payload[0].pc;
        b.local(FLAGS);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50); // no instruction tracing
        b.local(LEFT);
        b.i32(n);
        b.op(0x4f);
        b.op(0x71);
        if cursor {
            b.local(INDEX);
            b.op(0x45);
            b.op(0x71);
        }
        b.op(0x04);
        b.byte(0x40);

        // LOADED holds the whole laps. A zero counter wraps after 2^width
        // decrements, strictly more than any u32 budget can pay for.
        b.local(self.counter);
        b.mask(self.width);
        b.op(0x22);
        b.u(A.into());
        b.local(LEFT);
        b.i32(n);
        b.op(0x6e);
        b.op(0xad);
        b.op(0x22);
        b.u(LOADED.into());
        b.local(A);
        b.i64(1);
        b.op(0x7d);
        b.local(LOADED);
        b.op(0x54);
        b.op(0x1b);
        b.set(LOADED);
        self.emit_payload(b);

        // No packed operation touches RFLAGS. Feed the original DEC its
        // last input so even a cut in the following payload sees exact flags.
        b.local(self.counter);
        b.local(LOADED);
        b.op(0x7d);
        b.i64(1);
        b.op(0x7c);
        b.set(self.counter);
        emit_pure(b, self.dec, entry);
        b.local(LEFT);
        b.local(LOADED);
        b.op(0xa7);
        b.i32(n);
        b.op(0x6c);
        b.op(0x6b);
        b.set(LEFT);

        b.local(self.counter);
        b.op(0x50);
        b.local(LEFT);
        b.op(0x45);
        b.op(0x72);
        b.op(0x04);
        b.byte(0x40);
        b.location(self.branch.pc, entry);
        b.set(LAST);
        b.location(self.branch.pc.wrapping_add(u64::from(self.branch.rule.length)), entry);
        b.local(START);
        b.local(self.counter);
        b.op(0x50);
        b.op(0x1b);
        b.set(PC);
        b.op(0x0c);
        b.u(2); // shared materialization exit
        b.op(0x0b);
        b.op(0x0b);
    }
}
