//! A deliberately narrow code shape: one entry, adjacent, pure register ALUs,
//! and a final conditional jump back to the entry or outside the region.
//! Everything else stays on the existing compiler. No memory reads or host
//! callbacks can fault or suspend between two instructions of this block.
use super::*;
use crate::region::Operation;

mod counted;
mod dec_jnz;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) mod handoff_lap;
#[cfg(any(test, target_arch = "wasm32"))]
mod handoff_diamond;

pub(super) use dec_jnz::DecLatch;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) use dec_jnz::HandoffCountdown;

pub(super) const MAX_LENGTH: usize = 64;
const GROUP: u32 = 32;
const TAIL: u32 = 33;

pub(super) struct RegisterLoop<'a> {
    begin: u64,
    operations: &'a [Operation],
    branch_pc: u64,
    condition: u8,
    fallthrough: u64,
}

/// A pure countdown across direct jumps, or a narrow countdown that cannot
/// use the whole-Qword register loop.
pub(super) struct CountdownLoop<'a> {
    chain: RegisterLoop<'a>,
    latch: dec_jnz::DecLatch<'a>,
}

impl CountdownLoop<'_> {
    pub(super) fn emit(&self, b: &mut Bytes, cursor: bool) {
        b.op(0x03);
        b.byte(0x40); // the only backedge is the guest JNZ
        b.op(0x02);
        b.byte(0x40); // common exit
        self.latch.emit(b, &self.chain, cursor);
        self.emit_cut(b, cursor);
        b.op(0x0b);
        b.op(0x0b);
    }

    // A resume selects a starting label once. Every remaining operation
    // falls straight through, including direct jumps in the certified chain.
    // Only a real cut needs a result PC, LAST and the full arithmetic flags.
    fn emit_cut(&self, b: &mut Bytes, cursor: bool) {
        let chain = &self.chain;
        let n = chain.operations.len() + 1;
        // Label depths below the final operation, from inside out.
        const INVALID: u64 = 0;
        const ADD: u64 = INVALID + 1;
        const SUB: u64 = ADD + 1;
        const EXIT: u64 = SUB + 1;
        const HEADER: u64 = EXIT + 1;
        for _ in 0..EXIT {
            b.op(0x02);
            b.byte(0x40); // SUB flags, ADD flags, invalid cursor
        }
        if cursor {
            for _ in 0..n {
                b.op(0x02);
                b.byte(0x40);
            }
            // Header cuts, including tails after a paid batch, start
            // directly at operation zero. Only an interior entry selects.
            b.local(INDEX);
            b.op(0x45);
            b.op(0x0d);
            b.u(0);
            b.local(INDEX);
            b.op(0x0e);
            b.u(n as u64);
            for i in 0..=n {
                b.u(i as u64);
            }
        }
        for (i, op) in chain.operations.iter().enumerate() {
            if cursor {
                b.op(0x0b);
            }
            let next = chain.operations.get(i + 1);
            let next_pc = next.map_or(chain.branch_pc, |op| op.pc);
            // From the stop test, cross the remaining labels and the
            // invalid-cursor block. Then choose ADD, SUB or ready flags.
            let remaining = if cursor { n - i - 1 } else { 0 };
            let target = match op.rule.instruction {
                Instruction::Alu(kind @ (Alu::Add | Alu::Sub), ..) => {
                    // A jump can be the next cut. DEC preserves carry, and
                    // an adjacent ADD/SUB overwrites all arithmetic flags.
                    let live = match next.map(|o| o.rule.instruction) {
                        Some(Instruction::Jump(_)) => ARITHMETIC,
                        Some(Instruction::Alu(Alu::Dec, ..)) => CF,
                        _ => 0,
                    };
                    RegisterArithmetic::from(op).emit(b, live);
                    if kind == Alu::Sub { SUB } else { ADD }
                }
                _ => {
                    emit_pure(b, op, chain.begin); // DEC or a direct jump
                    EXIT
                }
            };
            debit(b, 1);
            b.local(LEFT);
            b.op(0x45);
            b.op(0x04);
            b.byte(0x40);
            b.location(op.pc, chain.begin);
            b.set(LAST);
            b.location(next_pc, chain.begin);
            b.set(PC);
            b.op(0x0c);
            b.u(1 + remaining as u64 + target);
            b.op(0x0b);
        }
        if cursor {
            b.op(0x0b); // JNZ is itself a legal resume point
            b.i32(0);
            b.set(INDEX);
        }
        debit(b, 1);
        b.location(chain.branch_pc, chain.begin);
        b.set(LAST);
        condition(b, chain.condition);
        b.op(0x04);
        b.byte(0x40);
        b.local(START);
        b.set(PC);
        b.local(LEFT);
        b.op(0x0d);
        b.u(1 + HEADER); // from the taken arm back to the header
        b.op(0x05);
        b.location(chain.fallthrough, chain.begin);
        b.set(PC);
        b.op(0x0b);
        b.op(0x0c);
        b.u(EXIT);
        b.op(0x0b);
        b.op(0x00); // invalid cursor
        b.op(0x0b);
        publish_arithmetic(b, Alu::Add, Width::Qword, ARITHMETIC);
        b.op(0x0c);
        b.u(1);
        b.op(0x0b);
        publish_arithmetic(b, Alu::Sub, Width::Qword, ARITHMETIC);
    }
}

impl<'a> RegisterLoop<'a> {
    // Keep the same selector for the scoped and ordinary compilation paths.
    #[inline(never)]
    pub(super) fn select(plan: &'a Plan, direct_loops: bool) -> (Option<Self>, Option<CountdownLoop<'a>>) {
        let Some(chain) = Self::from_plan(plan) else {
            let latch = direct_loops.then(|| {
                let chain = Self::read_operations(plan.entry, &plan.operations, true)?;
                let latch = dec_jnz::DecLatch::recognize(&chain)?;
                Some(CountdownLoop { chain, latch })
            }).flatten();
            return (None, latch);
        };
        let last = chain.operations.last().expect("nonempty register loop");
        let narrow = matches!(last.rule.instruction, Instruction::Alu(_, Width::Dword, ..));
        // The whole-Qword body cannot resume an interior budget cut.
        // A Direct countdown uses the same resumable path as DEC r32.
        if direct_loops || narrow {
            if let Some(latch) = dec_jnz::DecLatch::recognize(&chain) {
                return (None, Some(CountdownLoop { chain, latch }));
            }
            if narrow {
                return (None, None);
            }
        }
        (Some(chain), None)
    }

    fn from_plan(plan: &'a Plan) -> Option<Self> {
        Self::from_operations(plan.entry, &plan.operations)
    }

    fn from_operations(entry: u64, all: &'a [Operation]) -> Option<Self> {
        Self::read_operations(entry, all, false)
    }

    fn read_operations(entry: u64, all: &'a [Operation], direct_handoffs: bool) -> Option<Self> {
        let (branch, body) = all.split_last()?;
        let operations = body;
        if operations.is_empty() || operations.len() + 1 > MAX_LENGTH {
            return None;
        }
        let mut expected = entry;
        for (i, op) in operations.iter().enumerate() {
            if op.pc != expected
                || op.rule.length == 0
                || !matches!(op.taken, Target::Inside(j) if j as usize == i + 1)
            {
                return None;
            }
            let next = expected.wrapping_add(op.rule.length as u64);
            match op.rule.instruction {
                Instruction::Jump(delta) if direct_handoffs => {
                    expected = next.wrapping_add(delta as u64);
                    continue;
                }
                Instruction::Alu(
                    Alu::Add | Alu::Adc | Alu::Sub | Alu::Sbb | Alu::Inc | Alu::Dec | Alu::Compare,
                    Width::Qword,
                    Operand::Register(_),
                    Operand::Register(_) | Operand::Immediate(_),
                ) => {}
                Instruction::Alu(
                    Alu::Dec,
                    Width::Dword,
                    Operand::Register(_),
                    Operand::Immediate(1),
                ) if i + 1 == operations.len() => {}
                _ => return None,
            }
            expected = next;
        }
        let Instruction::Branch(cc, displacement) = branch.rule.instruction else {
            return None;
        };
        let Target::Outside(exit) = branch.fallthrough else {
            return None;
        };
        let next = branch.pc.wrapping_add(branch.rule.length as u64);
        if expected != branch.pc
            || branch.rule.length == 0
            || cc >= 16
            || !matches!(branch.taken, Target::Inside(0))
            || next.wrapping_add(displacement as u64) != entry
            || exit.pc != next
        {
            return None;
        }
        Some(Self {
            begin: entry,
            operations,
            branch_pc: branch.pc,
            condition: cc,
            fallthrough: next,
        })
    }

    /// Full grants need one check at the loop header. A short grant stops at
    /// the same guest prefix without replaying any completed operation.
    pub(super) fn emit(&self, b: &mut Bytes) {
        if let Some(counted) = counted::Counted::recognize(self) {
            // This userspace binding executes synchronously in non-shared Wasm
            // memory with no host calls in the admitted region. LEFT is the
            // owner's current grant, not a fresh one per lap. A caller with an
            // earlier observation must shorten it. Keep the ordinary path
            // when the guest requests instruction tracing; this is not a
            // claim to implement debug traps or asynchronous machine IRQs.
            b.local(FLAGS);
            b.i64(1 << 8);
            b.op(0x83);
            b.op(0x50);
            b.op(0x04);
            b.byte(0x40);
            counted.emit(b, self);
            b.op(0x05);
            self.emit_iterated(b, None);
            b.op(0x0b);
        } else {
            self.emit_iterated(b, dec_jnz::DecLatch::recognize(self));
        }
    }

    fn emit_iterated(&self, b: &mut Bytes, latch: Option<dec_jnz::DecLatch<'_>>) {
        let n = self.operations.len() + 1;
        b.op(0x02);
        b.byte(0x40); // shared architectural exit
        if let Some(latch) = latch {
            latch.emit(b, self, false);
        }
        b.op(0x03);
        b.byte(0x40); // loop header
        b.local(LEFT);
        b.i32(n as i32);
        b.op(0x49); // unsigned remaining < n?
        b.op(0x04);
        b.byte(0x40);
        // After an exactly exhausted, taken backedge, retain that branch's LAST.
        b.local(LEFT);
        b.op(0x45);
        b.op(0x0d);
        b.u(2);
        self.emit_grouped_prefix(b);
        b.op(0x0b);
        self.emit_full(b, n as i32);
        b.op(0x0b); // loop
        b.op(0x0b); // shared exit
    }

    fn emit_full(&self, b: &mut Bytes, n: i32) {
        // In an uninterrupted full iteration only ADC/SBB consume earlier
        // flags. A backwards pass finds the producers of their carry; an
        // INC/DEC at the end must also preserve the incoming carry for exits.
        let (last, earlier) = self
            .operations
            .split_last()
            .expect("nonempty register loop");
        let last = RegisterArithmetic::from(last);
        let mut keep_carry = last.reads_carry() || last.preserves_carry();
        let mut live = [false; MAX_LENGTH];
        for (i, op) in earlier.iter().enumerate().rev() {
            let op = RegisterArithmetic::from(op);
            live[i] = !op.preserves_carry() && keep_carry;
            keep_carry = op.reads_carry() || (op.preserves_carry() && keep_carry);
        }
        for (op, carry) in earlier.iter().zip(live) {
            RegisterArithmetic::from(op).emit(b, if carry { CF } else { 0 });
        }

        // Only the condition observes flags here. The final producer stays in
        // Wasm locals until the branch either exits or takes a nonempty grant.
        let condition_mask = condition_lanes(self.condition);
        last.emit(b, condition_mask);
        condition(b, self.condition);
        b.set(INDEX);
        debit(b, n);
        b.location(self.branch_pc, self.begin);
        b.set(LAST);
        b.local(START);
        b.location(self.fallthrough, self.begin);
        b.local(INDEX);
        b.op(0x1b); // select next guest PC
        b.set(PC);

        b.local(INDEX);
        b.local(LEFT);
        b.op(0x45);
        b.op(0x45); // at least one instruction will run in the next iteration
        b.op(0x71);
        b.op(0x04);
        b.byte(0x40);
        // The next operation defines every non-carry lane; no observer can
        // see those old values on this edge. Carry alone may survive a prefix.
        let first = RegisterArithmetic::from(&self.operations[0]);
        if first.reads_carry() || first.preserves_carry() {
            last.publish(b, CF & !condition_mask);
        }
        b.op(0x0c);
        b.u(1); // loop, through the taken/nonempty if
        b.op(0x0b);
        // Fallthrough or an exactly exhausted taken backedge publishes every
        // defined lane. State that predates this operation is already in FLAGS.
        last.publish(b, ARITHMETIC & !condition_mask);
    }

    // h is the number completed since this entry. At a partial stop h>=1.
    fn finish(&self, b: &mut Bytes, h: usize, depth: u32) {
        let op = &self.operations[h - 1];
        let last = RegisterArithmetic::from(op);
        last.publish(b, ARITHMETIC & !self.prefix_carry(h - 1));
        b.location(op.pc, self.begin);
        b.set(LAST);
        b.location(op.pc.wrapping_add(op.rule.length as u64), self.begin);
        b.set(PC);
        b.i32(0);
        b.set(LEFT);
        b.op(0x0c);
        b.u(depth as u64);
    }

    // Even a short grant executes at least one operation when it continues.
    // Save carry before its producer's temporaries are overwritten, only if
    // the next operation needs it as an input or preserves it through a stop.
    fn prefix_carry(&self, i: usize) -> u64 {
        if let Some(next) = self.operations.get(i + 1) {
            let next = RegisterArithmetic::from(next);
            if next.reads_carry() || next.preserves_carry() {
                return CF;
            }
        }
        0
    }

    fn emit_grouped_prefix(&self, b: &mut Bytes) {
        // Divide the short grant into whole groups and one residual prefix.
        // Only that last group needs instruction-level checks. Since the
        // grant is shorter than the full block, the guest branch is not run.
        let g = group_width(self.operations.len() + 1);
        b.local(LEFT);
        b.i32(g.trailing_zeros() as i32);
        b.op(0x76);
        b.set(GROUP);
        b.local(LEFT);
        b.i32((g - 1) as i32);
        b.op(0x71);
        b.set(TAIL);
        for (j, chunk) in self.operations.chunks(g).enumerate() {
            let first = j * g;
            let complete = chunk.len() == g;
            if complete {
                b.local(GROUP);
                b.i32(j as i32);
                b.op(0x4b); // q>j unsigned
                b.op(0x04);
                b.byte(0x40);
                for (i, op) in chunk.iter().enumerate() {
                    RegisterArithmetic::from(op).emit(b, self.prefix_carry(first + i));
                }
                b.op(0x05); // group with the stopping point
            }
            // For the final incomplete chunk, q>j is impossible.
            let extra = u32::from(complete);
            if first != 0 {
                b.local(TAIL);
                b.op(0x45);
                b.op(0x04);
                b.byte(0x40);
                self.finish(b, first, 3 + extra);
                b.op(0x0b);
            }
            for (i, op) in chunk.iter().enumerate() {
                RegisterArithmetic::from(op).emit(b, self.prefix_carry(first + i));

                b.local(TAIL);
                b.i32((i + 1) as i32);
                b.op(0x46);
                b.op(0x04);
                b.byte(0x40);
                self.finish(b, first + i + 1, 3 + extra);
                b.op(0x0b);
            }
            b.op(0x00); // given q==j, the remainder must have exited above
            if complete {
                b.op(0x0b);
            }
        }
        // All short-body groups were complete, and the grant stopped exactly
        // at the end of the last group, immediately before the guest Jcc.
        if self.operations.len() % g == 0 {
            self.finish(b, self.operations.len(), 2);
        }
    }
}

// Choose the nearest power of two to sqrt(n), rounding ties toward smaller
// code/shorter serial tail. This is strictly a code-generation choice.
fn group_width(n: usize) -> usize {
    let mut lo = 1usize;
    while 4 * lo * lo <= n {
        lo *= 2;
    }
    if 4 * n > 9 * lo * lo { 2 * lo } else { lo }
}

fn debit(b: &mut Bytes, n: i32) {
    b.local(LEFT);
    b.i32(n);
    b.op(0x6b);
    b.set(LEFT);
}
#[derive(Clone, Copy)]
struct RegisterArithmetic {
    op: Alu,
    dst: Operand,
    src: Operand,
}
impl From<&Operation> for RegisterArithmetic {
    fn from(op: &Operation) -> Self {
        let Instruction::Alu(op, Width::Qword, dst, src) = op.rule.instruction else {
            unreachable!("checked by RegisterLoop::from_plan")
        };
        Self { op, dst, src }
    }
}
impl RegisterArithmetic {
    fn reads_carry(self) -> bool {
        matches!(self.op, Alu::Adc | Alu::Sbb)
    }
    fn preserves_carry(self) -> bool {
        matches!(self.op, Alu::Inc | Alu::Dec)
    }
    fn defines(self) -> u64 {
        if self.preserves_carry() {
            ARITHMETIC & !CF
        } else {
            ARITHMETIC
        }
    }
    fn emit(self, b: &mut Bytes, requested: u64) {
        arithmetic(
            b,
            self.op,
            Width::Qword,
            self.dst,
            self.src,
            self.defines() & requested,
        );
    }
    fn publish(self, b: &mut Bytes, requested: u64) {
        publish_arithmetic(b, self.op, Width::Qword, self.defines() & requested);
    }
}
