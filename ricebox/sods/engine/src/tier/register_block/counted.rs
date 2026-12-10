//! Constant work for a particularly common single-entry register loop. The
//! caller already knows its three true instruction boundaries and grants only
//! a synchronous, unobserved prefix. A code-shape match cannot grant authority.
use super::*;

pub(super) struct Counted {
    accumulator: RegisterArithmetic,
    decrement: RegisterArithmetic,
    x: u32,
    n: u32,
    step: u64,
}

impl Counted {
    pub(super) fn recognize(loop_: &RegisterLoop<'_>) -> Option<Self> {
        let [first, second] = loop_.operations else {
            return None;
        };
        if loop_.condition != 5 {
            return None;
        } // JNZ, back to the verified head
        let accumulator = RegisterArithmetic::from(first);
        let decrement = RegisterArithmetic::from(second);
        let (Operand::Register(x), Operand::Immediate(step)) = (accumulator.dst, accumulator.src)
        else {
            return None;
        };
        let (Operand::Register(n), Operand::Immediate(1)) = (decrement.dst, decrement.src) else {
            return None;
        };
        if !matches!(accumulator.op, Alu::Add) && !matches!((accumulator.op, step), (Alu::Inc, 1)) {
            return None;
        }
        if decrement.op != Alu::Dec
            || x.high
            || n.high
            || x.index >= 16
            || n.index >= 16
            || x.index == n.index
        {
            return None;
        }
        Some(Self {
            accumulator,
            decrement,
            x: REGS + u32::from(x.index),
            n: REGS + u32::from(n.index),
            step,
        })
    }

    pub(super) fn emit(&self, b: &mut Bytes, loop_: &RegisterLoop<'_>) {
        b.op(0x02);
        b.byte(0x40); // exit, with an exact unused balance in LEFT
        // For a positive counter q=min(floor(B/3),n). Zero means 2^64
        // laps, never zero laps: the quotient of a u32 grant already fits.
        b.local(LEFT);
        b.i32(3);
        b.op(0x6e);
        b.set(GROUP);
        b.local(self.n);
        b.op(0x50);
        b.op(0x45); // count != 0
        b.local(self.n);
        b.local(GROUP);
        b.op(0xad);
        b.op(0x54); // count < q unsigned
        b.op(0x71);
        b.op(0x04);
        b.byte(0x40);
        b.local(self.n);
        b.op(0xa7);
        b.set(GROUP);
        b.op(0x0b);

        b.local(GROUP);
        b.op(0x04);
        b.byte(0x40); // no last producer when q=0
        b.local(GROUP);
        b.i32(1);
        b.op(0x6b);
        b.op(0xad);
        b.set(LOADED);
        // Advance to just BEFORE the last lap, not to its final state. The
        // last individual ADD (or the untouched incoming CF for INC) is what
        // the final DEC has to preserve. Reuse the ordinary flag writers.
        b.local(self.x);
        b.local(LOADED);
        b.i64(self.step);
        b.op(0x7e);
        b.op(0x7c);
        b.set(self.x);
        b.local(self.n);
        b.local(LOADED);
        b.op(0x7d);
        b.set(self.n);
        self.accumulator.emit(b, CF);
        self.decrement.emit(b, ARITHMETIC);
        b.local(LEFT);
        b.local(GROUP);
        b.i32(3);
        b.op(0x6c);
        b.op(0x6b);
        b.set(LEFT);
        b.location(loop_.branch_pc, loop_.begin);
        b.set(LAST);
        b.local(self.n);
        b.op(0x50);
        b.op(0x04);
        b.byte(0x40);
        b.location(loop_.fallthrough, loop_.begin);
        b.set(PC);
        b.op(0x0c);
        b.u(2); // real fallthrough: discard no surplus caller fuel
        b.op(0x0b);
        b.op(0x0b);

        // With no fallthrough the next PC is the original head and at most
        // two ordinary operations fit. Each can be the externally exposed cut.
        let ops = [self.accumulator, self.decrement];
        for (i, op) in ops.into_iter().enumerate() {
            b.local(LEFT);
            b.op(0x45);
            b.op(0x0d);
            b.u(0);
            op.emit(b, ARITHMETIC);
            let source = &loop_.operations[i];
            b.location(source.pc, loop_.begin);
            b.set(LAST);
            b.location(
                source.pc.wrapping_add(u64::from(source.rule.length)),
                loop_.begin,
            );
            b.set(PC);
            debit(b, 1);
        }
        b.op(0x0b);
    }
}
