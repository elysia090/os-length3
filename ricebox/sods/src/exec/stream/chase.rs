//! A single-successor lap that loads but never stores. Memory is then
//! invariant across laps, so the lap is a function of its registers.
//! Laps run natively; once the registers outside a counter repeat, the
//! rest of the budget reduces modulo the period, as in a list cycle.
use crate::{
    arch::x86::{Cpu, decode::{Alu, Instruction as I, Operand, Segment, Width}},
    ir::{Op, Value},
    jit::region::{Plan, Target},
    mem::{Memory, PAGE, READ},
};

enum Step {
    Load(Width, u8, crate::arch::x86::decode::Address, u64),
    Op(Op, u64),
}

/// The tail branch reads flags from either a counter step by one, which
/// fixes the exit lap in advance, or from the chased registers.
#[derive(Clone, Copy)]
enum Guard {
    Counter(u8),
    State,
}

pub(crate) struct Chase {
    steps: Box<[Step]>,
    // Instructions in one lap, the tail branch included.
    length: u32,
    // Registers stepped by a constant and read by nothing else.
    counters: Box<[(u8, Width, u64)]>,
    counter: u16,
    guard: Guard,
    cc: u8,
    exit: u64,
    head: u64,
    tail: u64,
}

impl Chase {
    pub(super) fn cost(&self) -> u32 { self.length }

    pub(super) fn at(plan: &Plan, tail: usize) -> Option<Self> {
        let ops = &plan.operations;
        let I::Branch(cc, _) = ops[tail].rule.instruction else { return None };
        let Target::Inside(head) = ops[tail].taken else { return None };
        if ops.get(head as usize)?.pc >= ops[tail].pc { return None; }
        let mut steps = Vec::new();
        let mut at = head as usize;
        let mut loads = 0;
        let mut length = 1;
        while at != tail {
            length += 1;
            let op = ops.get(at)?;
            if steps.len() >= 32 { return None; }
            let next = op.pc.wrapping_add(op.rule.length.into());
            match op.rule.instruction {
                I::Mov(w @ (Width::Dword | Width::Qword), Operand::Register(r), Operand::Memory(a))
                    if a.segment == Segment::Flat && !a.narrow => {
                    loads += 1;
                    steps.push(Step::Load(w, r.index, a, next));
                }
                I::Jump(_) | I::Nop => {}
                i => {
                    let op = Op::lower(i)?;
                    if !matches!(op, Op::Address(..) | Op::Move(..) | Op::Product(..) | Op::Exchange(..)
                        | Op::Extend { .. } | Op::Shift(..) | Op::ByteSwap(..) | Op::Nop)
                        && !matches!(op, Op::Arithmetic(a, ..) if !matches!(a, Alu::Adc | Alu::Sbb)) {
                        return None;
                    }
                    steps.push(Step::Op(op, next));
                }
            }
            at = match (op.taken, op.fallthrough) {
                (Target::Inside(j), Target::Outside(_)) | (Target::Outside(_), Target::Inside(j)) => j as usize,
                (Target::Inside(j), Target::Inside(k)) if j == k => j as usize,
                _ => return None,
            };
        }
        if loads == 0 { return None; }
        let registers = |s: &Step| match *s {
            Step::Load(_, r, a, _) => 1u16 << r | a.base.map_or(0, |i| 1 << i) | a.index.map_or(0, |i| 1 << i),
            Step::Op(op, _) => op.registers(),
        };
        // A counter: one Add/Sub/Inc/Dec by an immediate, nothing else touches it.
        let mut counters = Vec::new();
        let mut counter = 0u16;
        for s in &steps {
            if let Step::Op(Op::Arithmetic(op @ (Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec), w, r, src), _) = *s {
                let delta = match (op, src) {
                    (Alu::Inc, _) => 1,
                    (Alu::Dec, _) => u64::MAX,
                    (Alu::Add, Value::Immediate(c)) => c,
                    (Alu::Sub, Value::Immediate(c)) => c.wrapping_neg(),
                    _ => continue,
                };
                let bit = 1u16 << r.index;
                if steps.iter().filter(|t| registers(t) & bit != 0).count() == 1 {
                    counters.push((r.index, w, delta));
                    counter |= bit;
                }
            }
        }
        // Flags reach the tail from its last writer, and nothing else reads them.
        let writer = steps.iter().rposition(|s| matches!(s, Step::Op(op, _) if op.written_arithmetic_flags() != 0))?;
        let guard = match steps[writer] {
            Step::Op(Op::Arithmetic(Alu::Add | Alu::Sub | Alu::Inc | Alu::Dec, w, r, _), _)
                if counter & (1 << r.index) != 0 => {
                let &(_, _, d) = counters.iter().find(|c| c.0 == r.index)?;
                if cc != 5 || (d & w.mask() != 1 && d & w.mask() != w.mask()) { return None; }
                Guard::Counter(r.index)
            }
            Step::Op(op, _) if registers(&steps[writer]) & counter == 0
                && crate::arch::x86::FlagTest::for_condition(cc).mask() & !op.written_arithmetic_flags() == 0 => Guard::State,
            _ => return None,
        };
        Some(Self {
            steps: steps.into(), length, counters: counters.into(), counter, guard, cc,
            exit: ops[tail].pc.wrapping_add(ops[tail].rule.length.into()), head: ops[head as usize].pc, tail: ops[tail].pc,
        })
    }

    fn lap(&self, cpu: &mut Cpu, read: &impl Fn(u64, usize) -> Option<u64>) -> Option<()> {
        for s in self.steps.iter() {
            match *s {
                Step::Load(w, r, a, next) => {
                    let va = cpu.address_with_stack(a, next, None);
                    let v = read(va, if w == Width::Qword { 8 } else { 4 })?;
                    cpu.write(crate::arch::x86::decode::Register { index: r, high: false }, w, v);
                }
                Step::Op(op, next) => { op.apply(cpu, next); }
            }
        }
        Some(())
    }

    /// A lap only changes registers and flags; a failed read undoes it.
    fn lap_or_restore(&self, cpu: &mut Cpu, read: &impl Fn(u64, usize) -> Option<u64>) -> bool {
        let (registers, flags) = (cpu.registers, cpu.flags);
        if self.lap(cpu, read).is_some() { return true; }
        (cpu.registers, cpu.flags) = (registers, flags);
        false
    }

    fn key(&self, cpu: &Cpu) -> [u64; 16] {
        std::array::from_fn(|i| if self.counter & (1 << i) != 0 { 0 } else { cpu.registers[i] })
    }

    /// Laps until the counter's step yields zero, the exiting one included.
    fn exit_lap(&self, cpu: &Cpu) -> u64 {
        let Guard::Counter(i) = self.guard else { return u64::MAX };
        let Some(&(r, w, d)) = self.counters.iter().find(|c| c.0 == i) else { return u64::MAX };
        let v = cpu.registers[usize::from(r)] & w.mask();
        let k = if d & w.mask() == 1 { v.wrapping_neg() & w.mask() } else { v };
        if k == 0 { w.mask().wrapping_add(1).max(1) } else { k }
    }

    pub(super) fn apply(&self, cpu: &mut Cpu, memory: &Memory, left: u32) -> Option<(u32, u64, u64)> {
        let budget = u64::from(left / self.cost());
        if budget < 2 || cpu.flags & ((1 << 8) | (1 << 18)) != 0 { return None; }
        let laps = budget.min(self.exit_lap(cpu));
        // Plain pages only: a device read may have effects.
        let pages = memory.word_pages().map(|p| p.0.try_borrow()).transpose().ok()?;
        if pages.is_none() && memory.is_external() { return None; }
        let read = |va: u64, n: usize| -> Option<u64> {
            match &pages {
                Some(ram) => {
                    let offset = va as usize % PAGE;
                    if n > PAGE - offset { return None; }
                    let at = ram.plain_page(va, READ)? * PAGE + offset;
                    Some(crate::mem::load_word(&ram.pages.data(at / PAGE)[offset..offset + n]))
                }
                None => memory.read(va, n).ok(),
            }
        };
        let ram = &read;
        let mut sim = cpu.clone();
        let ram = &ram;
        let mut done = 0u64;
        let (mut power, mut lambda) = (1u64, 0u64);
        let mut tortoise = self.key(&sim);
        let mut exited = false;
        while done < laps {
            if !self.lap_or_restore(&mut sim, ram) { break; }
            done += 1;
            if !sim.condition(self.cc) { exited = true; break; }
            if done == laps { break; }
            lambda += 1;
            let key = self.key(&sim);
            if key == tortoise {
                // Periodic from here with period lambda; a state guard
                // held through a whole period, so it holds forever.
                let mut rest = (laps - done) % lambda;
                if rest == 0 { rest = lambda; }
                let skipped = laps - done - rest;
                for &(r, w, d) in self.counters.iter() {
                    let i = usize::from(r);
                    let v = sim.registers[i].wrapping_add(skipped.wrapping_mul(d));
                    sim.write(crate::arch::x86::decode::Register { index: r, high: false }, w, v);
                }
                done += skipped;
                for _ in 0..rest {
                    if !self.lap_or_restore(&mut sim, ram) { break; }
                    done += 1;
                    if !sim.condition(self.cc) { exited = true; break; }
                }
                break;
            }
            if lambda == power { tortoise = key; power *= 2; lambda = 0; }
        }
        if done == 0 { return None; }
        let paid = u32::try_from(done * u64::from(self.cost())).ok()?;
        *cpu = sim;
        let next = if exited { self.exit } else { self.head };
        cpu.pc = next;
        Some((paid, self.tail, next))
    }
}
