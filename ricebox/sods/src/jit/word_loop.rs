//! Counted Qword loops over one advancing source pointer:
//!
//! ```text
//! head: mov (src), tmp      ; load
//!       ...                 ; copy: store tmp to (dst), advance src and dst
//!                           ; fold: add tmp to sum, advance src
//!       dec counter
//!       jnz head
//! ```
//!
//! The middle steps keep their guest order, so a cut can expose every
//! intermediate state. The loop has no host calls or hidden address parts.
use crate::{
    arch::x86::decode::{Address, Alu, Instruction, Operand, Register, Segment, Width},
    exec::rules::Rule,
    jit::region::{Exit, ExitKind, Operation, Plan, Target},
};

/// One instruction between the load and the latch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Store { destination: u8 },
    Add { sum: u8 },
    Advance { register: u8, writes_flags: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WordLoop {
    pub(crate) source: u8,
    pub(crate) scratch: u8,
    pub(crate) counter: u8,
    pub(crate) width: Width,
    /// Middle steps in guest order: three for a copy, two for a fold.
    pub(crate) steps: [Step; 3],
    pub(crate) middle: u8,
    /// Offsets of each instruction from the load, then of the exit.
    pub(crate) offsets: [u8; 7],
}

impl WordLoop {
    /// Instructions in one lap: the load, the middle steps, DEC and JNZ.
    pub(crate) fn lap(&self) -> usize {
        usize::from(self.middle) + 3
    }

    pub(crate) fn middle(&self) -> &[Step] {
        &self.steps[..usize::from(self.middle)]
    }

    /// The destination pointer, when the loop copies.
    pub(crate) fn destination(&self) -> Option<u8> {
        self.middle().iter().find_map(|s| match *s {
            Step::Store { destination } => Some(destination),
            _ => None,
        })
    }

    pub(crate) fn copy(ops: &[Operation]) -> Option<Self> {
        Self::recognize(ops).filter(|s| s.destination().is_some())
    }

    pub(crate) fn recognize(ops: &[Operation]) -> Option<Self> {
        Self::with_middle(ops, 3).or_else(|| Self::with_middle(ops, 2))
    }

    fn with_middle(ops: &[Operation], middle: usize) -> Option<Self> {
        let lap = middle + 3;
        let body = ops.get(..lap)?;
        let (load, dec, branch) = (&body[0], &body[lap - 2], &body[lap - 1]);
        let (scratch, source) = word_load(load.rule.instruction)?;
        let (counter, width, displacement) = word_countdown(dec.rule.instruction, branch.rule.instruction)?;

        // A pointer advances once, after its address is used: the load has
        // used the source, the destination is not used before the store.
        let mut steps = [Step::Add { sum: 0 }; 3];
        let (mut destination, mut sum, mut advanced) = (None, None, 0u32);
        for (step, op) in steps.iter_mut().zip(&body[1..=middle]) {
            *step = match op.rule.instruction {
                Instruction::Mov(Width::Qword, Operand::Memory(write), Operand::Register(value))
                    if value == scratch && destination.is_none() =>
                {
                    let d = word_base(write, 0)?;
                    destination = Some(d);
                    Step::Store { destination: d }
                }
                Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(dst), Operand::Register(src))
                    if src == scratch && !dst.high && sum.is_none() =>
                {
                    sum = Some(dst.index);
                    Step::Add { sum: dst.index }
                }
                instruction => {
                    let (register, writes_flags) = word_advance(instruction)?;
                    let bit = 1u32.checked_shl(u32::from(register))?;
                    if advanced & bit != 0 || (register != source && Some(register) != destination) {
                        return None;
                    }
                    advanced |= bit;
                    Step::Advance { register, writes_flags }
                }
            };
        }
        let other = match (middle, destination, sum) {
            (3, Some(d), None) if advanced == (1 << source) | (1 << d) => d,
            (2, None, Some(s)) if advanced == 1 << source => s,
            _ => return None,
        };
        let mut seen = 0u16;
        for register in [source, scratch.index, counter, other] {
            let bit = 1u16.checked_shl(u32::from(register))?;
            if seen & bit != 0 {
                return None;
            }
            seen |= bit;
        }

        let mut offsets = [0u8; 7];
        for (i, op) in body.iter().enumerate() {
            if load.pc.checked_add(u64::from(offsets[i]))? != op.pc || !(1..=15).contains(&op.rule.length) {
                return None;
            }
            offsets[i + 1] = offsets[i].checked_add(op.rule.length)?;
            // A copy also owns every fallthrough. A fold may leave at a cut.
            let next = |t: Target| matches!(t, Target::Inside(j) if j as usize == i + 1);
            if i + 1 < lap && !(next(op.taken) && (destination.is_none() || next(op.fallthrough))) {
                return None;
            }
        }
        let end = load.pc.checked_add(u64::from(offsets[lap]))?;
        if end.wrapping_add(displacement as u64) != load.pc
            || !matches!(branch.taken, Target::Inside(0))
            || match branch.fallthrough {
                Target::Inside(i) => ops.get(i as usize)?.pc != end,
                Target::Outside(exit) => exit.pc != end,
            }
        {
            return None;
        }
        // A copy owns its whole plan. A fold may lead a longer plan, but
        // not one that needs the stack import for another operation.
        let tail = &ops[lap..];
        if destination.is_some() {
            if !tail.is_empty() || !matches!(branch.fallthrough,
                Target::Outside(e) if matches!(e.kind, ExitKind::Cold | ExitKind::Handoff))
            {
                return None;
            }
        } else if tail.iter().any(|o| matches!(o.rule.instruction, Instruction::Push(..) | Instruction::Pop(..))) {
            return None;
        }
        Some(Self {
            source,
            scratch: scratch.index,
            counter,
            width,
            steps,
            middle: middle as u8,
            offsets,
        })
    }

    /// A fold reached by the interpreter: the five straight instructions
    /// at `entry`, each with the authority that admitted it.
    pub(crate) fn fold_at(
        entry: u64,
        mut lookup: impl FnMut(u64) -> Option<(Rule, crate::mem::index::SpanHandle)>,
    ) -> Option<Plan> {
        const LAP: u32 = 5;
        let (mut operations, mut dependencies) = (Vec::new(), Vec::new());
        let mut pc = entry;
        for i in 0..LAP {
            let (rule, authority) = lookup(pc)?;
            let after = pc.checked_add(u64::from(rule.length))?;
            let next = Target::Inside((i + 1) % LAP);
            let fallthrough = if i + 1 == LAP { Target::Outside(Exit { pc: after, kind: ExitKind::Cold }) } else { next };
            operations.push(Operation { pc, rule, taken: next, fallthrough });
            dependencies.push(authority);
            pc = after;
        }
        Self::recognize(&operations).filter(|s| s.destination().is_none())?;
        Some(Plan { entry, operations, dependencies, handoffs: 0, fanout: Vec::new(), tree: false })
    }
}

// The instruction forms, not their alias or exit proofs.
fn word_base(a: Address, displacement: i32) -> Option<u8> {
    (a.index.is_none() && a.displacement == displacement && !a.rip && !a.narrow && a.segment == Segment::Flat)
        .then_some(a.base?)
}

fn word_load(i: Instruction) -> Option<(Register, u8)> {
    let Instruction::Mov(Width::Qword, Operand::Register(r), Operand::Memory(a)) = i else { return None };
    (!r.high).then_some((r, word_base(a, 0)?))
}

fn word_advance(i: Instruction) -> Option<(u8, bool)> {
    match i {
        Instruction::Alu(Alu::Add, Width::Qword, Operand::Register(r), Operand::Immediate(8))
            if !r.high => Some((r.index, true)),
        Instruction::Lea(Width::Qword, r, a) if !r.high && word_base(a, 8)? == r.index =>
            Some((r.index, false)),
        _ => None,
    }
}

fn word_countdown(dec: Instruction, branch: Instruction) -> Option<(u8, Width, i64)> {
    let Instruction::Alu(Alu::Dec, w @ (Width::Dword | Width::Qword),
        Operand::Register(r), Operand::Immediate(1)) = dec else { return None };
    let Instruction::Branch(5, displacement) = branch else { return None };
    (!r.high).then_some((r.index, w, displacement))
}
