//! Runs a word loop one authorized page span at a time. Full laps move or
//! sum whole words, then replay the last lap's register steps so the final
//! values and flags are exact. A cut, split word or fault follows the
//! guest's instruction order with the same memory authority.
use super::{CallFrame, Cpu, Memory, SpanIndex};
use crate::{
    arch::x86::{decode::{Alu, Width}, ZF},
    jit::word_loop::{Step, WordLoop},
    mem::{CommittedWrite, Fault},
};

const TRAP: u64 = 1 << 8;
const ALIGNMENT_CHECK: u64 = 1 << 18;

struct Run<'a> {
    cpu: &'a mut Cpu,
    shape: WordLoop,
    entry: u64,
    left: u32,
    phase: usize,
    last: u64,
}

impl Run<'_> {
    fn pc(&self, phase: usize) -> u64 {
        self.entry.wrapping_add(u64::from(self.shape.offsets[phase]))
    }

    fn commit(&mut self, last: usize, next: usize, cost: u32) {
        self.left -= cost;
        self.last = self.pc(last);
        self.phase = next;
        self.cpu.pc = self.pc(next);
    }

    fn register(&mut self, index: u8) -> &mut u64 {
        &mut self.cpu.registers[usize::from(index)]
    }

    /// Applies a register step. A store is the caller's.
    fn step(&mut self, step: Step) {
        match step {
            Step::Store { .. } => {}
            Step::Add { sum } => {
                let (a, b) = (*self.register(sum), *self.register(self.shape.scratch));
                *self.register(sum) = self.cpu.arithmetic(Alu::Add, Width::Qword, a, b);
            }
            Step::Advance { register, writes_flags } => {
                let before = *self.register(register);
                *self.register(register) = if writes_flags {
                    self.cpu.arithmetic(Alu::Add, Width::Qword, before, 8)
                } else {
                    before.wrapping_add(8)
                };
            }
        }
    }

    fn dec(&mut self) {
        let (counter, width) = (self.shape.counter, self.shape.width);
        let before = *self.register(counter);
        *self.register(counter) = self.cpu.arithmetic(Alu::Dec, width, before, 1);
    }

    /// Runs whole laps from the load, at most up to the next page edge.
    fn full_laps(&mut self, memory: &mut Memory, index: &mut SpanIndex) -> Result<bool, Fault> {
        let s = self.shape;
        let lap = s.lap() as u32;
        let source = *self.register(s.source);
        let count = *self.register(s.counter) & s.width.mask();
        let limit = crate::solver::exit::countdown_laps(count, s.width.mask().count_ones(), self.left / lap);
        // Laps run, the last loaded word, and the sum of every loaded word.
        let (laps, last, total) = match s.destination() {
            Some(destination) => {
                let target = *self.register(destination);
                let Some((laps, last)) = memory.copy_words(source, target, limit, index) else {
                    return Ok(false);
                };
                (laps, last, 0)
            }
            None => {
                let Some((total, last, laps)) = memory.fold_readable_words(source, limit)? else {
                    return Ok(false);
                };
                (laps, last, total)
            }
        };
        // Move to the state after the last lap's load, then replay its
        // register steps: the last flag writer and DEC decide the flags.
        let prior = u64::from(laps) - 1;
        for step in s.middle() {
            match *step {
                Step::Advance { register, .. } => {
                    let r = self.register(register);
                    *r = r.wrapping_add(8 * prior);
                }
                Step::Add { sum } => {
                    let r = self.register(sum);
                    *r = r.wrapping_add(total.wrapping_sub(last));
                }
                Step::Store { .. } => {}
            }
        }
        *self.register(s.scratch) = last;
        for step in s.middle() {
            self.step(*step);
        }
        *self.register(s.counter) = count.wrapping_sub(prior);
        self.dec();
        let exit = if *self.register(s.counter) == 0 { s.lap() } else { 0 };
        self.commit(s.lap() - 1, exit, laps * lap);
        Ok(true)
    }

    fn run(&mut self, memory: &mut Memory, index: &mut SpanIndex) -> Result<(), Fault> {
        let s = self.shape;
        let lap = s.lap();
        while self.left != 0 && self.phase < lap {
            if self.phase == 0 && self.left >= 2 * lap as u32 && self.full_laps(memory, index)? {
                continue;
            }
            let next = match self.phase {
                0 => {
                    let source = *self.register(s.source);
                    *self.register(s.scratch) = memory.read(source, 8)?;
                    1
                }
                p if p < lap - 2 => {
                    let step = s.steps[p - 1];
                    if let Step::Store { destination } = step {
                        let (target, word) = (*self.register(destination), *self.register(s.scratch));
                        if matches!(memory.write_with_disposition(target, 8, word, index)?,
                            CommittedWrite::RevokedDependencies)
                        {
                            // The store revoked this code. Resume at its successor.
                            self.commit(p, p + 1, 1);
                            break;
                        }
                    }
                    self.step(step);
                    p + 1
                }
                p if p == lap - 2 => {
                    self.dec();
                    p + 1
                }
                _ => if self.cpu.flags & ZF != 0 { lap } else { 0 },
            };
            self.commit(self.phase, next, 1);
        }
        Ok(())
    }
}

pub(super) fn execute(frame: &mut CallFrame, budget: u32, shape: WordLoop) -> u32 {
    let phase = frame.scratch as u32 as usize;
    // A store needs the one mapping its alias proof assumed.
    if budget == 0 || phase >= shape.lap() || shape.destination().is_some() && !frame.single_mapping {
        return 0;
    }
    let memory = unsafe { &mut *frame.memory };
    let cpu = unsafe { &mut *frame.cpu };
    if !memory.local_read_scope() || cpu.flags & (TRAP | ALIGNMENT_CHECK) != 0 {
        return 0;
    }
    let entry = cpu.pc.wrapping_sub(u64::from(shape.offsets[phase]));
    let mut run = Run { cpu, shape, entry, left: budget, phase, last: 0 };
    frame.fault = run.run(memory, unsafe { &mut *frame.index }).err().map(crate::exec::Stop::Fault);
    frame.last_pc = run.last;
    budget - run.left
}

#[cfg(test)]
#[path = "../../../test/unit/exec/blocks/word_loop.rs"]
mod tests;
