//! A closed chain of pure register operations with a single conditional
//! backedge. A DEC/JNZ countdown may also contain verified direct jumps.
//! No operation in the chain reads memory or calls the host.
use super::*;
use crate::jit::region::Operation;

mod dec_jnz;
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) mod handoff_lap;
#[cfg(any(test, target_arch = "wasm32"))]
mod handoff_diamond;

pub(super) use dec_jnz::DecLatch;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) use dec_jnz::HandoffCountdown;

/// The schedule of a proved straight lap is independent of profile history.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy)]
pub(crate) struct CountdownDemand {
    pub(crate) counter: u8,
    pub(crate) width: Width,
    pub(crate) lap_work: u64,
}

#[cfg(target_arch = "wasm32")]
impl CountdownDemand {
    pub(crate) fn work(self, registers: &[u64; 16]) -> u64 {
        // The observed taken branch reaches the actual next counter value.
        // Charge only laps that can return, excluding the terminal lap.
        (registers[self.counter as usize] & self.width.mask())
            .saturating_sub(1)
            .saturating_mul(self.lap_work)
    }
}

// These steps still consume one unit and keep their own PC for short
// grants. Only their data/flags effect disappears from a certified lap.
// A 32-bit self-MOV clears the high half; a memory read can fault.
pub(super) fn preserves_registers_and_flags(instruction: Instruction) -> bool {
    match instruction {
        Instruction::Nop | Instruction::Jump(_) => true,
        Instruction::Mov(
            Width::Byte | Width::Word | Width::Qword,
            Operand::Register(dst),
            Operand::Register(src),
        ) => dst == src,
        _ => false,
    }
}

fn register_arithmetic(step: Instruction) -> bool {
    matches!(step,
        Instruction::Alu(
            Alu::Add | Alu::Adc | Alu::Sub | Alu::Sbb | Alu::Inc | Alu::Dec | Alu::Compare,
            Width::Qword,
            Operand::Register(_),
            Operand::Register(_) | Operand::Immediate(_),
        )
    )
}

// Padding or a standalone forward transfer does not prove arithmetic.
// Before deferring a prefix made only of transparent operations, check
// that the actual target can start the same register chain.
pub(crate) fn unfinished_register_chain(
    ops: &[Operation],
    following: impl FnOnce(u64) -> Option<Instruction>,
) -> bool {
    let mut arithmetic = false;
    for op in ops {
        match op.rule.instruction {
            Instruction::Jump(d) if d <= 0 => return false,
            step if preserves_registers_and_flags(step) => {}
            step if register_arithmetic(step) => arithmetic = true,
            Instruction::Alu(Alu::Dec, Width::Dword, Operand::Register(_), Operand::Immediate(1))
                if op.pc == ops.last().unwrap().pc => {}
            _ => return false,
        }
    }
    arithmetic || ops.last().is_some_and(|op| {
        matches!(op.rule.instruction, Instruction::Jump(_))
            && matches!(op.taken, Target::Outside(e) if following(e.pc).is_some_and(register_arithmetic))
    })
}

impl Plan {
    /// The ordered, owner-authorized entry plan can charge only paths that
    /// really reach the decrement. An early JE counts only through the
    /// matching full-width CMP; an edge into JE has no such proof.
    pub(crate) fn ordered_countdown_work(&self, cpu: &crate::arch::x86::Cpu) -> Option<u64> {
        let n = self.operations.len();
        if !(2..=(u64::BITS as usize)).contains(&n) { return None; }
        let latch = n - 1;
        let dec = latch - 1;
        let branch = self.operations[latch];
        if !matches!(branch.rule.instruction, Instruction::Branch(5, _))
            || !matches!(branch.taken, Target::Inside(0))
        { return None; }
        let decrement = self.operations[dec];
        let (width, counter) = match decrement.rule.instruction {
            Instruction::Alu(Alu::Dec, w, Operand::Register(r), Operand::Immediate(1))
            | Instruction::Alu(Alu::Sub, w, Operand::Register(r), Operand::Immediate(1)) => (w, r),
            _ => return None,
        };
        if !matches!(decrement.taken, Target::Inside(i) if i as usize == latch) { return None; }
        let remaining = cpu.read(counter, width);
        let mut laps = remaining.saturating_sub(1);
        let mut costs = [0u8; u64::BITS as usize];
        costs[dec] = 2;
        for i in (0..dec).rev() {
            let op = self.operations[i];
            let instruction = op.rule.instruction;
            if !register_only(instruction) || matches!(instruction, Instruction::Jump(0)) { continue; }
            match instruction {
                Instruction::Alu(Alu::Compare | Alu::Test, ..) => (),
                Instruction::Alu(_, _, Operand::Register(r), _)
                | Instruction::Mov(_, Operand::Register(r), _) | Instruction::Lea(_, r, _)
                    if r.index == counter.index => continue,
                _ => (),
            }
            let cost = |target| match target {
                Target::Inside(j) if (i + 1..=dec).contains(&(j as usize)) => costs[j as usize],
                _ => 0,
            };
            let mut next = cost(op.taken);
            if matches!(instruction, Instruction::Branch(..)) { next = next.min(cost(op.fallthrough)); }
            if next == 0
                && let Instruction::Alu(Alu::Compare, w, Operand::Register(r), Operand::Immediate(value)) = instruction
                && w == width && r == counter
                && matches!(op.taken, Target::Inside(j) if j as usize == i + 1)
                && let guard = self.operations[i + 1]
                && matches!(guard.rule.instruction, Instruction::Branch(4, _))
                && matches!(guard.taken, Target::Outside(exit) if exit.pc > branch.pc)
                && cost(guard.fallthrough) != 0
            {
                let limit = value & width.mask();
                if limit <= remaining { laps = laps.min(remaining - limit); }
                next = cost(guard.fallthrough) + 1;
            }
            if next != 0 { costs[i] = next + 1; }
        }
        Some(laps.saturating_mul(u64::from(costs[0])))
    }

    pub(crate) fn is_register_lap(&self) -> bool {
        !matches!(RegisterLoop::select(self), (None, None))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn countdown_demand(&self) -> Option<CountdownDemand> {
        if self.owner_local() {
            let shape = fp_tape::Shape::recognize(&self.operations)?;
            return Some(CountdownDemand {
                counter: shape.counter,
                width: shape.width,
                lap_work: self.operations.len() as u64,
            });
        }
        let chain = RegisterLoop::from_operations(self.entry, &self.operations)?;
        DecLatch::recognize(&chain)?.demand()
    }
}

pub(super) struct RegisterLoop<'a> {
    begin: u64,
    operations: &'a [Operation],
    branch_pc: u64,
    condition: u8,
    fallthrough: u64,
}

/// One exact schedule for both counter widths, with or without a cursor.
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
        self.chain.emit_cut(b, cursor);
        b.op(0x0b);
        b.op(0x0b);
    }
}

impl<'a> RegisterLoop<'a> {
    // An arithmetic operation can defer the full flag result only if the
    // next operation is another ALU. A jump could itself be the last step;
    // a conditional branch also needs flags at the point of observation.
    fn deferred_flags(op: &Operation, next: Option<&Operation>) -> Option<(Alu, u64)> {
        match (op.rule.instruction, next?.rule.instruction) {
            (Instruction::Alu(kind, Width::Qword, ..), Instruction::Alu(consumer, ..)) => {
                let carry = matches!(consumer, Alu::Adc | Alu::Sbb | Alu::Inc | Alu::Dec);
                Some((kind, if carry { CF } else { 0 }))
            }
            _ => None,
        }
    }

    // A cursor selects a block, then a label within that block. Bound
    // both table dimensions by 256 for up to 65,536 operations.
    fn labels(b: &mut Bytes, count: usize, outer: usize, shift: bool) {
        for _ in 0..count {
            b.op(0x02);
            b.byte(0x40);
        }
        b.local(INDEX);
        if shift {
            b.i32(8);
            b.op(0x76); // i32.shr_u
        }
        b.op(0x0e);
        b.u(count as u64);
        for i in 0..count {
            b.u(i as u64);
        }
        b.u((count + outer) as u64); // invalid cursor
    }

    // A resume selects a starting label once. Every remaining operation
    // falls straight through, including direct jumps in the certified chain.
    // Only a real cut needs a result PC, LAST and the full arithmetic flags.
    fn emit_cut(&self, b: &mut Bytes, cursor: bool) {
        let n = self.operations.len() + 1;
        // At most one publisher per arithmetic operation kind. All branches
        // into it still have the original operands, result and carry in locals.
        let mut kinds = [Alu::Add, Alu::Adc, Alu::Sub, Alu::Sbb, Alu::Inc, Alu::Dec, Alu::Compare];
        let mut used = 0;
        for pair in self.operations.windows(2) {
            if let Some((kind, _)) = Self::deferred_flags(&pair[0], Some(&pair[1]))
                && let Some(i) = kinds[used..].iter().position(|&k| k == kind)
            {
                kinds.swap(used, used + i);
                used += 1;
            }
        }
        let kinds = &kinds[..used];
        let exit = kinds.len() as u64 + 1; // flag publishers and invalid cursor
        let header = exit + 1;
        for _ in 0..exit {
            b.op(0x02);
            b.byte(0x40);
        }
        const WIDTH: usize = 256;
        let groups = n.div_ceil(WIDTH);
        if cursor && groups > 1 {
            Self::labels(b, groups, 0, true);
        }
        // Includes the closing branch, which is also a legal resume point.
        for i in 0..n {
            let end = (i / WIDTH * WIDTH + WIDTH).min(n);
            let outer = groups - 1 - i / WIDTH;
            if cursor {
                if i % WIDTH == 0 {
                    if groups > 1 {
                        b.op(0x0b); // selected group
                        b.local(INDEX);
                        b.i32(255);
                        b.op(0x71);
                        b.set(INDEX);
                    }
                    Self::labels(b, end - i, outer, false);
                }
                b.op(0x0b);
            }
            let Some(op) = self.operations.get(i) else { break };
            let next = self.operations.get(i + 1);
            let next_pc = next.map_or(self.branch_pc, |op| op.pc);
            let remaining = if cursor { outer + end - i - 1 } else { 0 };
            let target = if let Some((kind, live)) = Self::deferred_flags(op, next) {
                RegisterArithmetic::from(op).emit(b, live);
                1 + kinds.iter().position(|&k| k == kind).expect("registered flag publisher") as u64
            } else {
                emit_pure(b, op, self.begin);
                exit
            };
            debit(b, 1);
            b.local(LEFT);
            b.op(0x45);
            b.op(0x04);
            b.byte(0x40);
            b.location(op.pc, self.begin);
            b.set(LAST);
            b.location(next_pc, self.begin);
            b.set(PC);
            b.op(0x0c);
            b.u(1 + remaining as u64 + target);
            b.op(0x0b);
            if cursor && i + 1 == end {
                b.i32(0); // fall through to the beginning of the next group
                b.set(INDEX);
            }
        }
        if cursor {
            b.i32(0);
            b.set(INDEX);
        }
        debit(b, 1);
        b.location(self.branch_pc, self.begin);
        b.set(LAST);
        condition(b, self.condition);
        b.op(0x04);
        b.byte(0x40);
        b.local(START);
        b.set(PC);
        b.local(LEFT);
        b.op(0x0d);
        b.u(1 + header); // from the taken arm back to the header
        b.op(0x05);
        b.location(self.fallthrough, self.begin);
        b.set(PC);
        b.op(0x0b);
        b.op(0x0c);
        b.u(exit);
        b.op(0x0b);
        b.op(0x00); // invalid cursor
        for (i, &kind) in kinds.iter().enumerate() {
            b.op(0x0b);
            let live = if matches!(kind, Alu::Inc | Alu::Dec) { ARITHMETIC & !CF } else { ARITHMETIC };
            publish_arithmetic(b, kind, Width::Qword, live);
            let later = kinds.len() - i - 1;
            if later != 0 {
                b.op(0x0c);
                b.u(later as u64);
            }
        }
    }

    #[inline(never)]
    pub(super) fn select(plan: &'a Plan) -> (Option<Self>, Option<CountdownLoop<'a>>) {
        let Some(chain) = Self::from_operations(plan.entry, &plan.operations) else {
            return (None, None);
        };
        if let Some(latch) = DecLatch::recognize(&chain) {
            return (None, Some(CountdownLoop { chain, latch }));
        }
        // from_operations has proved each step to be arithmetic or
        // transparent. Keep the original ordinals for all partial laps.
        if chain.operations.iter().any(|op| register_arithmetic(op.rule.instruction)) {
            (Some(chain), None)
        } else {
            (None, None)
        }
    }

    fn from_operations(entry: u64, all: &'a [Operation]) -> Option<Self> {
        let (branch, body) = all.split_last()?;
        let operations = body;
        if operations.is_empty() {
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
                Instruction::Jump(delta) => {
                    expected = next.wrapping_add(delta as u64);
                    continue;
                }
                step if preserves_registers_and_flags(step) => {}
                step if register_arithmetic(step) => {}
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

    /// An interior cut first reaches the real branch. From the header we
    /// stay in the paid loop until exit or an incomplete final lap, without
    /// a cursor check on the hot backedge.
    pub(super) fn emit(&self, b: &mut Bytes, cursor: bool) {
        let n = self.operations.len() + 1;
        b.op(0x03);
        b.byte(0x40); // rejoin from the guest branch
        b.op(0x02);
        b.byte(0x40); // shared exit
        b.op(0x02);
        b.byte(0x40); // enter the exact cut
        if cursor {
            b.local(INDEX);
            b.op(0x0d);
            b.u(0);
        }
        b.op(0x03);
        b.byte(0x40); // whole laps
        b.local(LEFT);
        b.i32(n as i32);
        b.op(0x49);
        b.op(0x04);
        b.byte(0x40);
        if cursor {
            b.i32(0);
            b.set(INDEX); // the prior whole lap used INDEX for its condition
        }
        b.op(0x0c);
        b.u(2);
        b.op(0x0b);
        self.emit_full(b, n as i32);
        b.op(0x0c);
        b.u(2); // natural exit or exactly exhausted grant
        b.op(0x0b);
        b.op(0x0b);
        self.emit_cut(b, cursor);
        b.op(0x0b);
        b.op(0x0b);
    }

    fn emit_full(&self, b: &mut Bytes, n: i32) {
        // INC and DEC pass CF through. Each new carry producer only
        // needs to look up to the next one, which consumes CF for ADC/SBB.
        // The searches are disjoint; if none follows, CF survives to exit.
        // Full laps charge every step. Only arithmetic can change state.
        // The last producer supplies Jcc even when padding precedes it.
        let mut effects = self.operations.iter()
            .filter(|op| !preserves_registers_and_flags(op.rule.instruction))
            .map(RegisterArithmetic::from);
        let last = effects.next_back().expect("a register lap contains arithmetic");
        while let Some(op) = effects.next() {
            let live = !op.preserves_carry()
                && effects.clone().chain([last]).find(|next| !next.preserves_carry())
                    .is_none_or(|next| next.reads_carry());
            op.emit(b, if live { CF } else { 0 });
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
        // A cut in leading padding can observe every flag from this
        // lap. An arithmetic first step can only consume or preserve CF.
        let head = &self.operations[0];
        let live = if preserves_registers_and_flags(head.rule.instruction) {
            ARITHMETIC
        } else {
            let first = RegisterArithmetic::from(head);
            if first.reads_carry() || first.preserves_carry() { CF } else { 0 }
        };
        last.publish(b, live & !condition_mask);
        b.op(0x0c);
        b.u(1); // loop, through the taken/nonempty if
        b.op(0x0b);
        // Fallthrough or an exactly exhausted taken backedge publishes every
        // defined lane. State that predates this operation is already in FLAGS.
        last.publish(b, ARITHMETIC & !condition_mask);
    }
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
    width: Width,
    dst: Operand,
    src: Operand,
}
impl From<&Operation> for RegisterArithmetic {
    fn from(op: &Operation) -> Self {
        let Instruction::Alu(op, width, dst, src) = op.rule.instruction else {
            unreachable!("checked by RegisterLoop::read_operations")
        };
        Self { op, width, dst, src }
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
            self.width,
            self.dst,
            self.src,
            self.defines() & requested,
        );
    }
    fn publish(self, b: &mut Bytes, requested: u64) {
        publish_arithmetic(b, self.op, Width::Qword, self.defines() & requested);
    }
}
