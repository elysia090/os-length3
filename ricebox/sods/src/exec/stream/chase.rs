//! A single-successor lap that loads but never stores. Memory is then
//! invariant across laps, so the lap is a function of its registers.
//! Laps run natively; once the registers outside a counter repeat, the
//! rest of the budget reduces modulo the period, as in a list cycle.
use crate::{
    arch::x86::{Cpu, decode::{Alu, Instruction as I, Operand, Segment, Width}},
    ir::Op,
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
    // Steps that are counter steps, by position.
    counting: u64,
    // Registers the other steps write: the state that can repeat.
    chased: Box<[u8]>,
    // The period last found; a hint for the next search.
    cycle: std::cell::Cell<u64>,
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
            if steps.len() >= 64 { return None; }
            let next = op.pc.wrapping_add(op.rule.length.into());
            match op.rule.instruction {
                I::Mov(w @ (Width::Dword | Width::Qword), Operand::Register(r), Operand::Memory(a))
                    if a.segment == Segment::Flat && !a.narrow => {
                    loads += 1;
                    steps.push(Step::Load(w, r.index, a, next));
                }
                I::Jump(_) | I::Nop => {}
                i => {
                    let op = Op::lower(i).filter(|op| op.load().is_none())?;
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
                    (Alu::Add, Operand::Immediate(c)) => c,
                    (Alu::Sub, Operand::Immediate(c)) => c.wrapping_neg(),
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
        let counting = steps.iter().enumerate().fold(0u64, |m, (i, s)| match *s {
            Step::Op(Op::Arithmetic(_, _, r, _), _) if counter & (1 << r.index) != 0 => m | 1 << i,
            _ => m,
        });
        let written = steps.iter().fold(0u16, |m, s| m | match *s {
            Step::Load(_, r, ..) => 1 << r,
            Step::Op(op, _) => op.registers(),
        }) & !counter;
        let chased = (0..16).filter(|r| written & (1 << r) != 0).collect();
        Some(Self {
            steps: steps.into(), length, counters: counters.into(), counting, chased, cycle: Default::default(), guard, cc,
            exit: ops[tail].pc.wrapping_add(ops[tail].rule.length.into()), head: ops[head as usize].pc, tail: ops[tail].pc,
        })
    }

    /// One lap. A fast lap leaves out the counter steps, applied in bulk
    /// later; their flags never reach the guard.
    fn lap(&self, cpu: &mut Cpu, read: &impl Fn(u64, usize) -> Option<u64>, fast: bool) -> Option<()> {
        for (i, s) in self.steps.iter().enumerate() {
            match *s {
                Step::Load(w, r, a, next) => {
                    let va = cpu.address_with_stack(a, next, None);
                    let v = read(va, if w == Width::Qword { 8 } else { 4 })?;
                    cpu.write(crate::arch::x86::decode::Register { index: r, high: false }, w, v);
                }
                Step::Op(_, _) if fast && self.counting & (1 << i) != 0 => {}
                Step::Op(op, next) => { op.apply(cpu, next); }
            }
        }
        Some(())
    }

    fn key(&self, cpu: &Cpu) -> [u64; 16] {
        let mut key = [0; 16];
        for (k, &r) in key.iter_mut().zip(self.chased.iter()) { *k = cpu.registers[usize::from(r)]; }
        key
    }

    fn same(&self, key: &[u64; 16], cpu: &Cpu) -> bool {
        self.chased.iter().zip(key).all(|(&r, &v)| cpu.registers[usize::from(r)] == v)
    }

    fn step_counters(&self, cpu: &mut Cpu, laps: u64) {
        for &(r, w, d) in self.counters.iter() {
            let v = cpu.registers[usize::from(r)].wrapping_add(laps.wrapping_mul(d));
            cpu.write(crate::arch::x86::decode::Register { index: r, high: false }, w, v);
        }
    }

    /// Laps until the counter's step yields zero, the exiting one included.
    fn exit_lap(&self, cpu: &Cpu) -> u64 {
        let Guard::Counter(i) = self.guard else { return u64::MAX };
        let Some(&(r, w, d)) = self.counters.iter().find(|c| c.0 == i) else { return u64::MAX };
        let v = cpu.registers[usize::from(r)] & w.mask();
        let k = if d & w.mask() == 1 { v.wrapping_neg() & w.mask() } else { v };
        if k == 0 { w.mask().wrapping_add(1).max(1) } else { k }
    }

    /// Run `laps` laps, all but the last fast. Err holds the laps that
    /// completed before a read failed.
    fn run(&self, cpu: &Cpu, read: &impl Fn(u64, usize) -> Option<u64>, laps: u64) -> Result<(u64, bool, Cpu), u64> {
        let mut sim = cpu.clone();
        let mut left = laps - 1;
        let (mut done, mut skipped) = (0u64, 0u64);
        // A state guard is read every lap; it held through a whole period,
        // so it holds forever once the state repeats.
        let state = matches!(self.guard, Guard::State);
        let skip = |left: &mut u64, lambda: u64| { let s = *left - *left % lambda; *left -= s; s };
        // Brent's search, first trying the period of an earlier call. Memory
        // may have changed since, so the period is checked, never assumed.
        let (mut power, mut lambda, mut tortoise, mut open) = (self.cycle.get().max(1), 0u64, self.key(&sim), true);
        while left > 0 {
            if self.lap(&mut sim, read, true).is_none() { return Err(done + skipped); }
            left -= 1;
            done += 1;
            if state && !sim.condition(self.cc) {
                // No earlier lap exits, so the run bounded by this one is
                // exact: its last lap runs with its counter steps.
                return self.run(cpu, read, done + skipped);
            }
            if open {
                lambda += 1;
                if self.same(&tortoise, &sim) {
                    open = false;
                    self.cycle.set(lambda);
                    skipped += skip(&mut left, lambda);
                } else if lambda == power {
                    tortoise = self.key(&sim);
                    power *= 2;
                    lambda = 0;
                }
            }
        }
        self.step_counters(&mut sim, done + skipped);
        if self.lap(&mut sim, read, false).is_none() { return Err(done + skipped); }
        let exited = !sim.condition(self.cc);
        Ok((done + skipped + 1, exited, sim))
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
        let (done, exited, sim) = match self.run(cpu, &read, laps) {
            Ok(r) => r,
            // Replay exactly the laps before the failed read.
            Err(0) => return None,
            Err(good) => self.run(cpu, &read, good).ok()?,
        };
        let paid = u32::try_from(done * u64::from(self.cost())).ok()?;
        let mut sim = sim;
        std::mem::swap(cpu, &mut sim);
        let next = if exited { self.exit } else { self.head };
        cpu.pc = next;
        Some((paid, self.tail, next))
    }
}
