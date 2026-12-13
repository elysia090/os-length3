//! A full lap of ADD/SUB operations followed by DEC and JNZ. The loop
//! still executes every arithmetic operation; the count need not be invariant
//! under the preceding operations and there is no trip-count prediction.
use super::*;

pub(in crate::tier) struct DecLatch<'a> {
    body: &'a [Operation],
    producer: RegisterArithmetic,
    width: Width,
    counter: u32,
}

fn gpr(operand: Operand) -> Option<u32> {
    match operand {
        Operand::Register(r) if !r.high && r.index < 16 => Some(REGS + u32::from(r.index)),
        _ => None,
    }
}

impl<'a> DecLatch<'a> {
    pub(super) fn recognize(loop_: &RegisterLoop<'a>) -> Option<Self> {
        let (last, body) = loop_.operations.split_last()?;
        let (producer, earlier) = body.split_last()?;
        let Instruction::Alu(
            Alu::Dec,
            width @ (Width::Qword | Width::Dword),
            dst,
            Operand::Immediate(1),
        ) = last.rule.instruction else {
            return None;
        };
        if loop_.condition != 5 {
            return None;
        }
        for op in body {
            let op = RegisterArithmetic::from(op);
            if !matches!(op.op, Alu::Add | Alu::Sub) {
                return None;
            }
            gpr(op.dst)?;
            if !matches!(op.src, Operand::Immediate(_)) {
                gpr(op.src)?;
            }
        }
        Some(Self {
            body: earlier,
            producer: RegisterArithmetic::from(producer),
            width,
            counter: gpr(dst)?,
        })
    }

    // A 32-bit register write zeroes the high half even when the payload
    // has just written the same GPR. Never narrow before the guest DEC.
    fn truncate(&self, b: &mut Bytes) {
        if self.width == Width::Dword {
            b.op(0xa7); // i32.wrap_i64
            b.op(0xad); // i64.extend_i32_u
        }
    }

    pub(in crate::tier) fn for_entry(ops: &'a [Operation]) -> Option<Self> {
        let chain = RegisterLoop::from_operations(ops.first()?.pc, ops)?;
        Self::recognize(&chain)
    }

    // The final producer, DEC, and JNZ are not in the prefix.
    fn cost(&self) -> i32 {
        self.body.len() as i32 + 3
    }

    pub(in crate::tier) fn eligible(&self, b: &mut Bytes, grant: u32) {
        let n = self.cost();
        // A traced or short first grant stays on the ordinary iterated path.
        b.local(FLAGS);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50);
        b.local(grant);
        b.i32(n);
        b.op(0x4f); // i32.ge_u
        b.op(0x71);
    }

    pub(in crate::tier) fn laps(&self, b: &mut Bytes) {
        let n = self.cost();
        b.op(0x03);
        b.byte(0x40);
        for op in self.body {
            let op = RegisterArithmetic::from(op);
            b.value(op.dst, Width::Qword);
            b.value(op.src, Width::Qword);
            b.op(if op.op == Alu::Add { 0x7c } else { 0x7d });
            b.set(gpr(op.dst).expect("verified register destination"));
        }
        // A/B/RESULT keep the final ADD/SUB operands and result, even
        // when its destination or either input aliases the DEC register.
        self.producer.emit(b, 0);
        b.local(self.counter);
        b.i64(1);
        b.op(0x7d);
        self.truncate(b);
        b.set(self.counter);
        debit(b, n);
        b.local(self.counter);
        b.op(0x50);
        b.op(0x45); // JNZ
        b.local(LEFT);
        b.i32(n);
        b.op(0x4f);
        b.op(0x71);
        b.op(0x0d);
        b.u(0); // another whole lap
        b.op(0x0b);
    }

    pub(in crate::tier) fn publish(&self, b: &mut Bytes) {
        self.producer.publish(b, CF);
        // Reconstruct the DEC input at its own width without a second DEC.
        b.local(self.counter);
        b.set(RESULT);
        b.local(self.counter);
        b.i64(1);
        b.op(0x7c);
        self.truncate(b);
        b.set(A);
        b.i64(1);
        b.set(B);
        publish_arithmetic(b, Alu::Dec, self.width, ARITHMETIC & !CF);
    }

    pub(super) fn emit(&self, b: &mut Bytes, loop_: &RegisterLoop<'_>, cursor: bool) {
        self.eligible(b, LEFT);
        if cursor {
            // An interior resume must complete the exact suffix before
            // the original taken edge can rejoin this fast header.
            b.local(INDEX);
            b.op(0x45);
            b.op(0x71);
        }
        b.op(0x04);
        b.byte(0x40);
        self.laps(b);

        // Only a taken edge with a nonempty short grant can drop through.
        // Its first ADD/SUB replaces all six flags before any exposed cut.
        b.local(self.counter);
        b.op(0x50);
        b.local(LEFT);
        b.op(0x45);
        b.op(0x72);
        b.op(0x04);
        b.byte(0x40);
        self.publish(b);
        b.location(loop_.branch_pc, loop_.begin);
        b.set(LAST);
        b.location(loop_.fallthrough, loop_.begin);
        b.local(START);
        b.local(self.counter);
        b.op(0x50);
        b.op(0x1b);
        b.set(PC);
        b.op(0x0c);
        b.u(2); // shared architectural exit, preserving any surplus grant
        b.op(0x0b);
        b.op(0x0b);
    }
}
