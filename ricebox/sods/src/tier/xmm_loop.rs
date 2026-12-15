//! Owner-private XMM loops with dword inputs: PADDD, PSUBD and exact signed
//! i32 to binary64 conversion. No SIMD extension, guest memory or host calls.
use super::*;
use crate::{region::Operation, x86::VectorOp};

const LANES: u32 = 4;
const FIRST_LANE: u32 = LAST + 1;

pub(crate) enum OperationKind {
    Packed { dst: u8, src: u8, opcode: u8 },
    FromI32 { dst: u8, src: u8 },
}

pub(crate) fn decode(insn: Instruction) -> Option<OperationKind> {
    match insn {
        Instruction::VectorBinary(op, dst, Operand::Register(src))
            if dst < 16 && src.index < 16 && !src.high =>
        {
            let opcode = match op {
                VectorOp::Add(4) => 0x6a, // i32.add
                VectorOp::Sub(4) => 0x6b, // i32.sub
                _ => return None,
            };
            Some(OperationKind::Packed { dst, src: src.index, opcode })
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

fn offset(reg: u8, lane: u32) -> u64 {
    core::mem::offset_of!(crate::cpu::Cpu, vectors) as u64
        + 16 * u64::from(reg) + 4 * u64::from(lane)
}

fn load_lane(b: &mut Bytes, reg: u8, lane: u32) {
    b.local(CPU);
    b.op(0x28);
    b.u(2);
    b.u(offset(reg, lane));
}

fn store_lane(b: &mut Bytes, reg: u8, lane: u32) {
    b.op(0x36);
    b.u(2);
    b.u(offset(reg, lane));
}

impl OperationKind {
    /// An exact single-instruction cut. Even a self-alias reads both old lanes.
    pub(super) fn emit(self, b: &mut Bytes) {
        match self {
            Self::Packed { dst, src, opcode } => {
                for lane in 0..LANES {
                    b.local(CPU);
                    load_lane(b, dst, lane);
                    load_lane(b, src, lane);
                    b.op(opcode);
                    store_lane(b, dst, lane);
                }
            }
            Self::FromI32 { dst, src } => {
                // Every signed i32 is an exact binary64. MXCSR is unchanged,
                // and this legacy conversion never overwrites the upper lane.
                b.local(CPU);
                b.local(REGS + u32::from(src));
                b.op(0xa7);
                b.op(0xb7); // f64.convert_i32_s
                b.op(0x39); // f64.store
                b.u(3);
                b.u(offset(dst, 0));
            }
        }
    }
}

pub(super) struct XmmCountdown<'a> {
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
    pub(super) fn recognize(ops: &'a [Operation]) -> Option<Self> {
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
                OperationKind::Packed { dst, src, .. } => {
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

    pub(super) fn locals(&self) -> u32 {
        LANES * self.live.count_ones()
    }

    fn lane(&self, reg: u8, lane: u32) -> u32 {
        FIRST_LANE + LANES * (self.live & ((1 << reg) - 1)).count_ones() + lane
    }

    fn emit_payload(&self, b: &mut Bytes) {
        for reg in 0..16 {
            if self.live & (1 << reg) != 0 {
                for lane in 0..LANES {
                    load_lane(b, reg, lane);
                    b.set(self.lane(reg, lane));
                }
            }
        }

        // This memory-free plan no longer needs its cursor scratch pointer.
        b.local(LOADED);
        b.op(0xa7);
        b.set(SCRATCH);
        b.op(0x03);
        b.byte(0x40);
        for op in self.payload {
            match decode(op.rule.instruction).unwrap() {
                OperationKind::Packed { dst, src, opcode } => {
                    for lane in 0..LANES {
                        b.local(self.lane(dst, lane));
                        b.local(self.lane(src, lane));
                        b.op(opcode);
                        b.set(self.lane(dst, lane));
                    }
                }
                OperationKind::FromI32 { dst, src } => {
                    let reg = REGS + u32::from(src);
                    b.local(reg);
                    b.op(0xa7);
                    if reg == self.counter {
                        // DEC is batched. Reconstruct the low dword before
                        // this lap's DEC using the count of completed laps.
                        b.local(LOADED);
                        b.op(0xa7);
                        b.op(0x6b);
                        b.local(SCRATCH);
                        b.op(0x6a);
                    }
                    b.op(0xb7); // f64.convert_i32_s
                    b.op(0xbd); // i64.reinterpret_f64
                    b.op(0x22);
                    b.u(A.into());
                    b.op(0xa7);
                    b.set(self.lane(dst, 0));
                    b.local(A);
                    b.i64(32);
                    b.op(0x88);
                    b.op(0xa7);
                    b.set(self.lane(dst, 1));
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
                for lane in 0..LANES {
                    b.local(CPU);
                    b.local(self.lane(reg, lane));
                    store_lane(b, reg, lane);
                }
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
